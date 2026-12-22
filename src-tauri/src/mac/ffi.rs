//! Системные вызовы macOS: события клавиатуры и мыши, список окон, дерево специальных возможностей (AX).
#![allow(non_upper_case_globals, non_snake_case)]
use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::mach_port::CFMachPortRef;
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use std::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub w: f64,
    pub h: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub at: Point,
    pub size: Size,
}

pub type EventRef = *mut c_void;
pub type SourceRef = *mut c_void;
pub type TapCallback = unsafe extern "C" fn(proxy: *mut c_void, kind: u32, ev: EventRef, user: *mut c_void) -> EventRef;

pub const SHIFT: u64 = 0x20000;
pub const CONTROL: u64 = 0x40000;
pub const OPTION: u64 = 0x80000;
pub const COMMAND: u64 = 0x100000;

pub const FIELD_CLICKS: u32 = 1;
pub const FIELD_KEYCODE: u32 = 9;
pub const FIELD_TARGET_PID: u32 = 40;
pub const FIELD_USER: u32 = 42;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    pub fn CGEventSourceCreate(state: i32) -> SourceRef;
    pub fn CGEventSourceFlagsState(state: i32) -> u64;
    pub fn CGEventSourceSecondsSinceLastEventType(state: i32, kind: u32) -> f64;
    pub fn CGEventCreate(source: SourceRef) -> EventRef;
    pub fn CGEventCreateKeyboardEvent(source: SourceRef, key: u16, down: bool) -> EventRef;
    pub fn CGEventCreateMouseEvent(source: SourceRef, kind: u32, at: Point, button: u32) -> EventRef;
    pub fn CGEventCreateScrollWheelEvent2(source: SourceRef, units: u32, wheels: u32, w1: i32, w2: i32, w3: i32) -> EventRef;
    pub fn CGEventGetFlags(ev: EventRef) -> u64;
    pub fn CGEventSetFlags(ev: EventRef, flags: u64);
    pub fn CGEventGetLocation(ev: EventRef) -> Point;
    pub fn CGEventGetIntegerValueField(ev: EventRef, field: u32) -> i64;
    pub fn CGEventSetIntegerValueField(ev: EventRef, field: u32, v: i64);
    pub fn CGEventKeyboardSetUnicodeString(ev: EventRef, len: usize, s: *const u16);
    pub fn CGEventKeyboardGetUnicodeString(ev: EventRef, max: usize, len: *mut usize, s: *mut u16);
    pub fn CGEventPost(tap: u32, ev: EventRef);
    pub fn CGEventTapCreate(tap: u32, place: u32, options: u32, mask: u64, cb: TapCallback, user: *mut c_void) -> CFMachPortRef;
    pub fn CGEventTapEnable(tap: CFMachPortRef, on: bool);
    pub fn CGMainDisplayID() -> u32;
    pub fn CGDisplayBounds(id: u32) -> Rect;
    pub fn CGGetActiveDisplayList(max: u32, ids: *mut u32, n: *mut u32) -> i32;
    pub fn CGPreflightScreenCaptureAccess() -> bool;
    pub fn CGRequestScreenCaptureAccess() -> bool;
    fn CGWindowListCopyWindowInfo(option: u32, relative: u32) -> CFArrayRef;

    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> u8;
    fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
    fn AXUIElementCreateSystemWide() -> CFTypeRef;
    fn AXUIElementSetMessagingTimeout(el: CFTypeRef, secs: f32) -> i32;
    fn AXUIElementCopyAttributeValue(el: CFTypeRef, attr: CFStringRef, out: *mut CFTypeRef) -> i32;
    fn AXUIElementCopyMultipleAttributeValues(el: CFTypeRef, attrs: CFArrayRef, options: u32, out: *mut CFArrayRef) -> i32;
    fn AXUIElementSetAttributeValue(el: CFTypeRef, attr: CFStringRef, v: CFTypeRef) -> i32;
    fn AXUIElementPerformAction(el: CFTypeRef, action: CFStringRef) -> i32;
    fn AXUIElementCopyActionNames(el: CFTypeRef, out: *mut CFArrayRef) -> i32;
    fn AXUIElementGetTypeID() -> usize;
    fn AXValueGetTypeID() -> usize;
    fn AXValueGetValue(v: CFTypeRef, kind: u32, out: *mut c_void) -> u8;
    fn AXValueCreate(kind: u32, v: *const c_void) -> CFTypeRef;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    pub fn CFRelease(v: CFTypeRef);
}

/// Доступ «Универсальный доступ» (Accessibility). ask — показать системный запрос.
pub fn trusted(ask: bool) -> bool {
    let opts = CFDictionary::from_CFType_pairs(&[(CFString::from_static_string("AXTrustedCheckOptionPrompt").as_CFType(), CFBoolean::from(ask).as_CFType())]);
    unsafe { AXIsProcessTrustedWithOptions(opts.as_concrete_TypeRef() as CFDictionaryRef) != 0 }
}

pub fn displays() -> Vec<Rect> {
    let mut ids = [0u32; 16];
    let mut n = 0u32;
    unsafe {
        CGGetActiveDisplayList(16, ids.as_mut_ptr(), &mut n);
        ids[..n as usize].iter().map(|i| CGDisplayBounds(*i)).collect()
    }
}

// ---------------- окна ----------------

#[derive(Clone, Debug)]
pub struct WinInfo {
    pub id: u32,
    pub pid: i32,
    pub layer: i32,
    pub rect: Rect,
}

fn num(d: &CFDictionary<CFString, CFType>, key: &'static str) -> Option<f64> {
    d.find(&CFString::from_static_string(key))?.downcast::<CFNumber>()?.to_f64()
}

fn infos(option: u32, relative: u32) -> Vec<WinInfo> {
    let raw = unsafe { CGWindowListCopyWindowInfo(option, relative) };
    if raw.is_null() {
        return vec![];
    }
    let list: CFArray<CFDictionary<CFString, CFType>> = unsafe { CFArray::wrap_under_create_rule(raw) };
    list.iter()
        .filter_map(|d| {
            let b = d.find(&CFString::from_static_string("kCGWindowBounds"))?.downcast::<CFDictionary>()?;
            let b: CFDictionary<CFString, CFType> = unsafe { CFDictionary::wrap_under_get_rule(b.as_concrete_TypeRef()) };
            Some(WinInfo {
                id: num(&d, "kCGWindowNumber")? as u32,
                pid: num(&d, "kCGWindowOwnerPID")? as i32,
                layer: num(&d, "kCGWindowLayer")? as i32,
                rect: Rect { at: Point { x: num(&b, "X")?, y: num(&b, "Y")? }, size: Size { w: num(&b, "Width")?, h: num(&b, "Height")? } },
            })
        })
        .collect()
}

/// Окна на экране, сверху вниз.
pub fn on_screen() -> Vec<WinInfo> {
    infos(1 | 16, 0)
}

pub fn window_info(id: isize) -> Option<WinInfo> {
    if id <= 0 {
        return None;
    }
    infos(8, id as u32).into_iter().find(|w| w.id as isize == id)
}

// ---------------- дерево AX ----------------

/// Элемент интерфейса чужой программы.
#[derive(Clone)]
pub struct El(CFType);

pub enum Val {
    Str(String),
    Bool(bool),
    Num(f64),
    Point(Point),
    Size(Size),
    El(El),
    List(Vec<El>),
    None,
}

fn el(raw: CFTypeRef) -> Option<El> {
    if raw.is_null() || unsafe { core_foundation::base::CFGetTypeID(raw) } != unsafe { AXUIElementGetTypeID() } {
        return None;
    }
    Some(El(unsafe { CFType::wrap_under_get_rule(raw) }))
}

fn val(v: &CFType) -> Val {
    if let Some(s) = v.downcast::<CFString>() {
        return Val::Str(s.to_string());
    }
    if let Some(b) = v.downcast::<CFBoolean>() {
        return Val::Bool(b.into());
    }
    if let Some(n) = v.downcast::<CFNumber>() {
        return Val::Num(n.to_f64().unwrap_or(0.0));
    }
    if let Some(a) = v.downcast::<CFArray>() {
        return Val::List(a.iter().filter_map(|p| el(*p)).collect());
    }
    if let Some(e) = el(v.as_CFTypeRef()) {
        return Val::El(e);
    }
    if v.type_of() == unsafe { AXValueGetTypeID() } {
        let mut p = Point::default();
        let mut s = Size::default();
        unsafe {
            if AXValueGetValue(v.as_CFTypeRef(), 1, &mut p as *mut _ as *mut c_void) != 0 {
                return Val::Point(p);
            }
            if AXValueGetValue(v.as_CFTypeRef(), 2, &mut s as *mut _ as *mut c_void) != 0 {
                return Val::Size(s);
            }
        }
    }
    Val::None
}

impl El {
    pub fn app(pid: i32) -> El {
        let e = El(unsafe { CFType::wrap_under_create_rule(AXUIElementCreateApplication(pid)) });
        unsafe { AXUIElementSetMessagingTimeout(e.raw(), 1.5) };
        e
    }

    pub fn system() -> El {
        El(unsafe { CFType::wrap_under_create_rule(AXUIElementCreateSystemWide()) })
    }

    fn raw(&self) -> CFTypeRef {
        self.0.as_CFTypeRef()
    }

    pub fn get(&self, attr: &str) -> Val {
        let mut out: CFTypeRef = std::ptr::null();
        let r = unsafe { AXUIElementCopyAttributeValue(self.raw(), CFString::new(attr).as_concrete_TypeRef(), &mut out) };
        if r != 0 || out.is_null() {
            return Val::None;
        }
        val(&unsafe { CFType::wrap_under_create_rule(out) })
    }

    /// Несколько свойств одним запросом: дерево из сотен элементов иначе читается секунды.
    pub fn get_many(&self, attrs: &CFArray<CFString>) -> Vec<Val> {
        let mut out: CFArrayRef = std::ptr::null();
        let r = unsafe { AXUIElementCopyMultipleAttributeValues(self.raw(), attrs.as_concrete_TypeRef(), 0, &mut out) };
        if r != 0 || out.is_null() {
            return vec![];
        }
        let list: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(out) };
        list.iter().map(|v| val(&v)).collect()
    }

    pub fn str(&self, attr: &str) -> String {
        match self.get(attr) {
            Val::Str(s) => s,
            _ => String::new(),
        }
    }

    pub fn flag(&self, attr: &str) -> bool {
        matches!(self.get(attr), Val::Bool(true))
    }

    pub fn child(&self, attr: &str) -> Option<El> {
        match self.get(attr) {
            Val::El(e) => Some(e),
            _ => None,
        }
    }

    pub fn list(&self, attr: &str) -> Vec<El> {
        match self.get(attr) {
            Val::List(v) => v,
            _ => vec![],
        }
    }

    pub fn rect(&self) -> Option<Rect> {
        match (self.get("AXPosition"), self.get("AXSize")) {
            (Val::Point(at), Val::Size(size)) => Some(Rect { at, size }),
            _ => None,
        }
    }

    pub fn set_flag(&self, attr: &str, on: bool) -> bool {
        unsafe { AXUIElementSetAttributeValue(self.raw(), CFString::new(attr).as_concrete_TypeRef(), CFBoolean::from(on).as_CFTypeRef()) == 0 }
    }

    /// Место и размер окна.
    pub fn set_rect(&self, r: Rect) {
        let set = |attr: &str, kind: u32, v: *const c_void| unsafe {
            let ax = CFType::wrap_under_create_rule(AXValueCreate(kind, v));
            AXUIElementSetAttributeValue(self.raw(), CFString::new(attr).as_concrete_TypeRef(), ax.as_CFTypeRef());
        };
        set("AXPosition", 1, &r.at as *const _ as *const c_void);
        set("AXSize", 2, &r.size as *const _ as *const c_void);
    }

    pub fn act(&self, action: &str) -> bool {
        unsafe { AXUIElementPerformAction(self.raw(), CFString::new(action).as_concrete_TypeRef()) == 0 }
    }

    pub fn can(&self, action: &str) -> bool {
        let mut out: CFArrayRef = std::ptr::null();
        if unsafe { AXUIElementCopyActionNames(self.raw(), &mut out) } != 0 || out.is_null() {
            return false;
        }
        let list: CFArray<CFString> = unsafe { CFArray::wrap_under_create_rule(out) };
        list.iter().any(|a| a.to_string() == action)
    }

    /// Номер окна (CGWindowID). Функция не описана Apple, поэтому ищем её при запуске, а не связываем жёстко.
    pub fn window_id(&self) -> Option<u32> {
        type Get = unsafe extern "C" fn(CFTypeRef, *mut u32) -> i32;
        extern "C" {
            fn dlsym(handle: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void;
        }
        static F: std::sync::OnceLock<Option<Get>> = std::sync::OnceLock::new();
        let f = (*F.get_or_init(|| unsafe {
            let p = dlsym(-2isize as *mut c_void, c"_AXUIElementGetWindow".as_ptr());
            if p.is_null() { None } else { Some(std::mem::transmute::<*mut c_void, Get>(p)) }
        }))?;
        let mut id = 0u32;
        (unsafe { f(self.raw(), &mut id) } == 0 && id != 0).then_some(id)
    }
}

pub fn names(list: &[&str]) -> CFArray<CFString> {
    CFArray::from_CFTypes(&list.iter().map(|s| CFString::new(s)).collect::<Vec<_>>())
}

/// Окно программы по номеру; если номер узнать нельзя — по месту на экране.
pub fn ax_window(id: isize) -> Option<El> {
    let info = window_info(id)?;
    let all = El::app(info.pid).list("AXWindows");
    if let Some(w) = all.iter().find(|w| w.window_id() == Some(info.id)) {
        return Some(w.clone());
    }
    all.into_iter().find(|w| w.rect().is_some_and(|r| (r.at.x - info.rect.at.x).abs() < 3.0 && (r.at.y - info.rect.at.y).abs() < 3.0))
}
