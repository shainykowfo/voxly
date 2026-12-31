//! Перехват клавиатуры и мыши в Windows: WH_KEYBOARD_LL, WH_MOUSE_LL.
use super::*;
use std::sync::atomic::AtomicU32;
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyboardLayout, ToUnicodeEx};
#[cfg(not(test))]
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP};
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_TIME_CRITICAL};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Окно, в котором печатают (для сниппетов).
pub fn typing_window() -> isize {
    unsafe { GetForegroundWindow() as isize }
}

/// Нажата ли клавиша на самом деле. Тесты шлют события прямо в handle(), клавиатуры за ними нет.
#[cfg(not(test))]
pub fn is_down(vk: u16) -> bool {
    unsafe { GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 }
}
#[cfg(test)]
pub static TEST_UP: AtomicBool = AtomicBool::new(false);
#[cfg(test)]
pub fn is_down(_vk: u16) -> bool {
    !TEST_UP.load(Ordering::Relaxed)
}

/// Windows позвала бы перехват ещё раз прямо отсюда: с занятым замком он завис бы навсегда.
#[cfg(test)]
pub fn mask_menu() {
    assert!((0..200).any(|_| ST.try_lock().is_ok() || { std::thread::sleep(Duration::from_millis(1)); false }));
}

/// Пустое нажатие несуществующей клавиши, чтобы отпускание Win/Alt не открыло «Пуск» или меню окна.
#[cfg(not(test))]
pub fn mask_menu() {
    unsafe {
        let mut inputs: [INPUT; 2] = std::mem::zeroed();
        for (i, flags) in [0u32, KEYEVENTF_KEYUP].iter().enumerate() {
            inputs[i].r#type = INPUT_KEYBOARD;
            inputs[i].Anonymous.ki = KEYBDINPUT { wVk: 0xE8, wScan: 0, dwFlags: *flags, time: 0, dwExtraInfo: OWN_INPUT };
        }
        SendInput(2, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32);
    }
}

/// Символ клавиши в раскладке активного окна (для печатных сниппетов).
pub fn key_char(vk: u32, scan: u32, shift: bool) -> Option<char> { unsafe {
    let fg = GetForegroundWindow();
    let tid = GetWindowThreadProcessId(fg, std::ptr::null_mut());
    let layout = GetKeyboardLayout(tid);
    let mut state = [0u8; 256];
    if shift {
        state[VK_SHIFT as usize] = 0x80;
    }
    let mut buf = [0u16; 4];
    // флаг 0x4: не трогать состояние «мёртвых» клавиш
    let n = ToUnicodeEx(vk, scan, state.as_ptr(), buf.as_mut_ptr(), 4, 0x4, layout);
    if n == 1 {
        char::from_u32(buf[0] as u32)
    } else {
        None
    }
}}

/// Проверка: VOXLY_KEYLOG — что и с каким опозданием пришло в перехват, VOXLY_TEST_DROP — потерять отпускание правого Alt.
#[cfg(debug_assertions)]
static KEYLOG: AtomicBool = AtomicBool::new(false);
#[cfg(debug_assertions)]
static DROP: AtomicBool = AtomicBool::new(false);
/// Поток перехвата: ему отправляем просьбу поставить перехват заново.
static THREAD: AtomicU32 = AtomicU32::new(0);
/// Проход сверки клавиш.
const WATCH: Duration = Duration::from_millis(40);

unsafe extern "system" fn kbd_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
        let injected = kb.flags & LLKHF_INJECTED != 0;
        let ours = kb.dwExtraInfo == OWN_INPUT;
        let late = GetTickCount().wrapping_sub(kb.time);
        #[cfg(debug_assertions)]
        if DROP.load(Ordering::Relaxed) && kb.vkCode as u16 == VK_RMENU && kb.flags & LLKHF_UP != 0 {
            return CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam);
        }
        #[cfg(debug_assertions)]
        if KEYLOG.load(Ordering::Relaxed) && matches!(kb.vkCode as u16, VK_RMENU | VK_ESCAPE | VK_LCONTROL | 0xE8) {
            eprintln!("{} key {:#x} scan {:#x} msg {:#x} inj {injected} late {late} ms", chrono::Local::now().format("%H:%M:%S%.3f"), kb.vkCode, kb.scanCode, wparam);
        }
        // фальшивый LCtrl от AltGr (scan 0x21D) не считаем
        let altgr_ctrl = kb.vkCode as u16 == VK_LCONTROL && kb.scanCode & 0x200 != 0;
        // при записи сочетания прячем его и от окна настроек: иначе правый Alt сохранялся как левый Ctrl
        if altgr_ctrl && CAPTURE.load(Ordering::Relaxed) {
            return 1;
        }
        let down = kb.flags & LLKHF_UP == 0;
        if !ours && !altgr_ctrl {
            if injected && !ALLOW_INJECTED.load(Ordering::Relaxed) {
                foreign(kb.vkCode as u16, down);
            } else {
                // время клавиши иногда приходит нулевым или из будущего: такому не верим
                LATE.store(if late < 60_000 { late as u64 } else { 0 }, Ordering::Relaxed);
                let eat = handle(kb.vkCode as u16, kb.scanCode, down);
                LATE.store(0, Ordering::Relaxed);
                if eat {
                    return 1;
                }
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let m = &*(lparam as *const MSLLHOOKSTRUCT);
        let side = if m.mouseData >> 16 == 1 { VK_XBUTTON1 } else { VK_XBUTTON2 };
        let button = match wparam as u32 {
            WM_MBUTTONDOWN => Some((VK_MBUTTON, true)),
            WM_MBUTTONUP => Some((VK_MBUTTON, false)),
            WM_XBUTTONDOWN => Some((side, true)),
            WM_XBUTTONUP => Some((side, false)),
            _ => None,
        };
        let real = m.flags & LLMHF_INJECTED == 0 || ALLOW_INJECTED.load(Ordering::Relaxed);
        if let Some((vk, down)) = button.filter(|(vk, _)| real && (CAPTURE.load(Ordering::Relaxed) || bound(*vk))) {
            if handle(vk, 0, down) {
                return 1;
            }
        }
        if matches!(wparam as u32, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
            clicked();
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

/// Клавишу нажала или отпустила другая программа.
fn foreign(vk: u16, down: bool) {
    if let Ok(mut g) = ST.lock() {
        let st = g.get_or_insert_with(State::default);
        if down {
            st.foreign.insert(vk);
        } else {
            st.foreign.remove(&vk);
        }
    }
}

/// Под нагрузкой Windows может не дождаться перехвата, и отпускание клавиши до нас не дойдёт: запись шла бы без конца.
/// Поэтому сами сверяемся с настоящими клавишами, дописываем пропущенное и ставим перехват заново.
fn watch() {
    let run = || {
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
        let mut real = HashMap::new();
        loop {
            std::thread::sleep(WATCH);
            if CAPTURE.load(Ordering::Relaxed) {
                real.clear();
                continue;
            }
            for (vk, down) in find_missed(&mut real, clock(), is_down) {
                crate::log::log(&format!("hook: missed {} {}", vk_name(vk), if down { "down" } else { "up" }));
                handle(vk, 0, down);
                unsafe { PostThreadMessageW(THREAD.load(Ordering::Relaxed), WM_APP, 0, 0) };
            }
        }
    };
    let _ = std::thread::Builder::new().name("keys".into()).spawn(run);
}

pub fn start(tx: Tx) {
    let _ = TX.set(tx);
    #[cfg(debug_assertions)]
    {
        KEYLOG.store(std::env::var_os("VOXLY_KEYLOG").is_some(), Ordering::Relaxed);
        DROP.store(std::env::var_os("VOXLY_TEST_DROP").is_some(), Ordering::Relaxed);
    }
    watch();
    ALLOW_INJECTED.store(std::env::var_os("VOXLY_ALLOW_INJECTED").is_some(), Ordering::Relaxed);
    std::thread::Builder::new()
        .name("hooks".into())
        .spawn(|| unsafe {
            // Windows ждёт перехват доли секунды: на занятом процессоре он должен успеть первым
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            THREAD.store(GetCurrentThreadId(), Ordering::Relaxed);
            let hmod = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
            let mut kh = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kbd_proc), hmod, 0);
            let mut mh = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), hmod, 0);
            if kh.is_null() {
                crate::log::log("hook: SetWindowsHookExW FAILED");
                return;
            }
            crate::log::log("hook: installed");
            // Windows молча снимает low-level hook, если система подвисла (сон, крышка, нагрузка).
            // Раз в минуту, пока не пишем, ставим его заново.
            SetTimer(std::ptr::null_mut(), 0, 60_000, None);
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                if matches!(msg.message, WM_TIMER | WM_APP) && msg.hwnd.is_null() {
                    // залипшие «нажатые» клавиши сверяем с настоящими, иначе перехват никогда не обновится
                    let held = ST.lock().map(|mut g| g.as_mut().is_some_and(|st| { prune(st, 0, is_down); st.down.iter().any(|k| is_down(*k)) })).unwrap_or(false);
                    let busy = held || RECORDING.load(Ordering::Relaxed) || CAPTURE.load(Ordering::Relaxed);
                    if !busy || msg.message == WM_APP {
                        let fresh = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kbd_proc), hmod, 0);
                        if !fresh.is_null() {
                            UnhookWindowsHookEx(kh);
                            kh = fresh;
                        }
                        let fresh_m = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), hmod, 0);
                        if !fresh_m.is_null() {
                            if !mh.is_null() {
                                UnhookWindowsHookEx(mh);
                            }
                            mh = fresh_m;
                        }
                    }
                    continue;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            UnhookWindowsHookEx(kh);
            if !mh.is_null() {
                UnhookWindowsHookEx(mh);
            }
        })
        .expect("hook thread");
}

/// Ждём, пока пользователь отпустит модификаторы (иначе наш Ctrl+V превратится в Win+V и т.п.).
pub fn wait_modifiers_released(max_ms: u64) {
    let t0 = std::time::Instant::now();
    loop {
        let held = unsafe {
            [VK_LWIN, VK_RWIN, VK_LMENU, VK_RMENU, VK_LSHIFT, VK_RSHIFT, VK_LCONTROL, VK_RCONTROL].iter().any(|v| (GetAsyncKeyState(*v as i32) as u16) & 0x8000 != 0)
        };
        if !held || t0.elapsed().as_millis() as u64 > max_ms {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

