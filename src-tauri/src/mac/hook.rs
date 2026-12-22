//! Перехват клавиатуры и мыши в macOS: CGEventTap. Нужен доступ «Универсальный доступ» (Accessibility).
use super::*;
use crate::input::{vk_of_mac, OWN};
use crate::mac::*;
use core_foundation::base::TCFType;
use core_foundation::mach_port::{CFMachPort, CFMachPortRef};
use core_foundation::runloop::{kCFRunLoopCommonModes, CFRunLoop};
use std::ffi::c_void;
use std::sync::atomic::{AtomicI64, AtomicPtr, AtomicU32};

const LDOWN: u32 = 1;
const LUP: u32 = 2;
const RDOWN: u32 = 3;
const RUP: u32 = 4;
const KEYDOWN: u32 = 10;
const KEYUP: u32 = 11;
const FLAGS: u32 = 12;
const MDOWN: u32 = 25;
const OFF_TIMEOUT: u32 = 0xFFFF_FFFE;
const OFF_INPUT: u32 = 0xFFFF_FFFF;

/// Биты флагов, которые различают левую и правую клавишу.
const MODS: [(u64, u16); 8] = [(0x1, VK_LCONTROL), (0x2000, VK_RCONTROL), (0x20, VK_LMENU), (0x40, VK_RMENU), (0x2, VK_LSHIFT), (0x4, VK_RSHIFT), (0x8, VK_LWIN), (0x10, VK_RWIN)];

static TAP: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static HELD: AtomicU32 = AtomicU32::new(0);
static TARGET: AtomicI64 = AtomicI64::new(0);
static SWALLOW_LUP: AtomicBool = AtomicBool::new(false);
static SWALLOW_RUP: AtomicBool = AtomicBool::new(false);

/// Кому идёт набор: процесс — получатель события.
pub fn typing_window() -> isize {
    TARGET.load(Ordering::Relaxed) as isize
}

/// В macOS символ приходит вместе с событием, tap кладёт его в scan.
pub fn key_char(_vk: u32, scan: u32, _shift: bool) -> Option<char> {
    char::from_u32(scan).filter(|c| *c != '\0')
}

/// Отпускание Option или Command в macOS ничего не открывает.
pub fn mask_menu() {}

/// true — проглотить событие.
unsafe fn on_event(kind: u32, ev: EventRef) -> bool {
    match kind {
        KEYDOWN | KEYUP => {
            if CGEventGetIntegerValueField(ev, FIELD_USER) == OWN {
                return false;
            }
            TARGET.store(CGEventGetIntegerValueField(ev, FIELD_TARGET_PID), Ordering::Relaxed);
            let Some(vk) = vk_of_mac(CGEventGetIntegerValueField(ev, FIELD_KEYCODE) as u16) else { return false };
            let mut buf = [0u16; 4];
            let mut n = 0usize;
            CGEventKeyboardGetUnicodeString(ev, 4, &mut n, buf.as_mut_ptr());
            handle(vk, if n == 1 { buf[0] as u32 } else { 0 }, kind == KEYDOWN)
        }
        FLAGS => {
            if CGEventGetIntegerValueField(ev, FIELD_USER) == OWN {
                return false;
            }
            // сверяем все модификаторы сразу: пропущенное отпускание не «залипает»
            let flags = CGEventGetFlags(ev);
            let was = HELD.load(Ordering::Relaxed);
            let mut now = 0u32;
            let mut eat = false;
            for (i, (bit, _)) in MODS.iter().enumerate() {
                if flags & bit != 0 {
                    now |= 1 << i;
                }
            }
            HELD.store(now, Ordering::Relaxed);
            for (i, (_, vk)) in MODS.iter().enumerate() {
                let on = now & (1 << i) != 0;
                if on != (was & (1 << i) != 0) {
                    eat |= handle(*vk, 0, on);
                }
            }
            eat
        }
        LDOWN | RDOWN | MDOWN => {
            if let Ok(mut g) = ST.lock() {
                if let Some(st) = g.as_mut() {
                    st.word.clear(); // клик перенёс каретку — слово для сниппета сбрасываем
                }
            }
            if kind != MDOWN && PICKING.swap(false, Ordering::Relaxed) {
                if kind == LDOWN {
                    let p = CGEventGetLocation(ev);
                    SWALLOW_LUP.store(true, Ordering::Relaxed);
                    send(HotEvent::Pick(Some((p.x as i32, p.y as i32))));
                } else {
                    SWALLOW_RUP.store(true, Ordering::Relaxed);
                    send(HotEvent::Pick(None));
                }
                return true;
            }
            false
        }
        LUP => SWALLOW_LUP.swap(false, Ordering::Relaxed),
        RUP => SWALLOW_RUP.swap(false, Ordering::Relaxed),
        _ => false,
    }
}

unsafe extern "C" fn callback(_proxy: *mut c_void, kind: u32, ev: EventRef, _user: *mut c_void) -> EventRef {
    if kind == OFF_TIMEOUT || kind == OFF_INPUT {
        // доступ отозвали — не включаем, иначе система придержит весь ввод
        let tap = TAP.load(Ordering::Relaxed);
        if !tap.is_null() && trusted(false) {
            CGEventTapEnable(tap as CFMachPortRef, true);
        }
        return ev;
    }
    if on_event(kind, ev) {
        std::ptr::null_mut()
    } else {
        ev
    }
}

pub fn start(tx: Sender<HotEvent>) {
    let _ = TX.set(tx);
    std::thread::Builder::new()
        .name("hooks".into())
        .spawn(|| unsafe {
            let mask = [LDOWN, LUP, RDOWN, RUP, KEYDOWN, KEYUP, FLAGS, MDOWN].iter().fold(0u64, |m, k| m | 1 << k);
            let mut asked = false;
            loop {
                let port = if trusted(false) { CGEventTapCreate(1, 0, 0, mask, callback, std::ptr::null_mut()) } else { std::ptr::null_mut() };
                if port.is_null() {
                    if !asked {
                        asked = true;
                        crate::log::log("hook: waiting for the Accessibility permission");
                    }
                    std::thread::sleep(std::time::Duration::from_secs(2));
                    continue;
                }
                let tap = CFMachPort::wrap_under_create_rule(port);
                let Ok(src) = tap.create_runloop_source(0) else { return crate::log::log("hook: no run loop source") };
                TAP.store(port as *mut c_void, Ordering::Relaxed);
                CFRunLoop::get_current().add_source(&src, kCFRunLoopCommonModes);
                CGEventTapEnable(port, true);
                crate::log::log("hook: installed");
                CFRunLoop::run_current();
                return;
            }
        })
        .expect("hook thread");
}

/// Ждём, пока пользователь отпустит модификаторы (иначе наш Cmd+V превратится в Option+Cmd+V).
pub fn wait_modifiers_released(max_ms: u64) {
    let t0 = std::time::Instant::now();
    while unsafe { CGEventSourceFlagsState(1) } & (SHIFT | CONTROL | OPTION | COMMAND) != 0 && t0.elapsed().as_millis() as u64 <= max_ms {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
