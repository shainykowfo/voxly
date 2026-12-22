//! Перехват клавиатуры и мыши в Windows: WH_KEYBOARD_LL, WH_MOUSE_LL.
use super::*;
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyboardLayout, SendInput, ToUnicodeEx, INPUT, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Окно, в котором печатают (для сниппетов).
pub fn typing_window() -> isize {
    unsafe { GetForegroundWindow() as isize }
}

/// Пустое нажатие несуществующей клавиши, чтобы отпускание Win/Alt не открыло «Пуск» или меню окна.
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

unsafe extern "system" fn kbd_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
        let injected = kb.flags & LLKHF_INJECTED != 0;
        let ours = kb.dwExtraInfo == OWN_INPUT;
        // фальшивый LCtrl от AltGr (scan 0x21D) не считаем
        let altgr_ctrl = kb.vkCode as u16 == VK_LCONTROL && kb.scanCode & 0x200 != 0;
        if !ours && !altgr_ctrl && (!injected || ALLOW_INJECTED.load(Ordering::Relaxed)) {
            if handle(kb.vkCode as u16, kb.scanCode, wparam as u32 == WM_KEYDOWN || wparam as u32 == WM_SYSKEYDOWN) {
                return 1;
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let m = &*(lparam as *const MSLLHOOKSTRUCT);
        let msg = wparam as u32;
        if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
            if let Ok(mut g) = ST.lock() {
                if let Some(st) = g.as_mut() {
                    st.word.clear(); // клик перенёс каретку — слово для сниппета сбрасываем
                }
            }
        }
        if PICKING.load(Ordering::Relaxed) && m.flags & LLMHF_INJECTED == 0 {
            match msg {
                WM_LBUTTONDOWN => {
                    PICKING.store(false, Ordering::Relaxed);
                    SWALLOW_LUP.store(true, Ordering::Relaxed);
                    send(HotEvent::Pick(Some((m.pt.x, m.pt.y))));
                    return 1;
                }
                WM_RBUTTONDOWN => {
                    PICKING.store(false, Ordering::Relaxed);
                    SWALLOW_RUP.store(true, Ordering::Relaxed);
                    send(HotEvent::Pick(None));
                    return 1;
                }
                _ => {}
            }
        }
        if msg == WM_LBUTTONUP && SWALLOW_LUP.swap(false, Ordering::Relaxed) {
            return 1;
        }
        if msg == WM_RBUTTONUP && SWALLOW_RUP.swap(false, Ordering::Relaxed) {
            return 1;
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}
static SWALLOW_LUP: AtomicBool = AtomicBool::new(false);
static SWALLOW_RUP: AtomicBool = AtomicBool::new(false);

pub fn start(tx: Sender<HotEvent>) {
    let _ = TX.set(tx);
    ALLOW_INJECTED.store(std::env::var_os("VOXLY_ALLOW_INJECTED").is_some(), Ordering::Relaxed);
    std::thread::Builder::new()
        .name("hooks".into())
        .spawn(|| unsafe {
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
                if msg.message == WM_TIMER && msg.hwnd.is_null() {
                    let busy = RECORDING.load(Ordering::Relaxed) || CAPTURE.load(Ordering::Relaxed) || PICKING.load(Ordering::Relaxed) || ST.lock().map(|g| g.as_ref().map(|s| !s.down.is_empty()).unwrap_or(false)).unwrap_or(false);
                    if !busy {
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
                        // зависшие «нажатые» клавиши (пропущенное отпускание) — сверяем с реальным состоянием
                        if let Ok(mut g) = ST.lock() {
                            if let Some(st) = g.as_mut() {
                                st.down.retain(|k| (GetAsyncKeyState(*k as i32) as u16) & 0x8000 != 0);
                            }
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

