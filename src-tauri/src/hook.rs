//! Глобальный хук клавиатуры (WH_KEYBOARD_LL): клавиша диктовки, Esc (готово) и Enter (готово) во время записи.
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotEvent {
    /// Клавиша диктовки нажата.
    Down,
    /// Клавиша диктовки отпущена.
    Up,
    /// Пока клавиша зажата, нажали другую (AltGr+Q = @ и т.п.) — это не диктовка.
    OtherKey,
    Cancel,
    Enter,
}

pub const MODE_CTRL_WIN: u8 = 0;
pub const MODE_RIGHT_ALT: u8 = 1;
pub const MODE_RIGHT_CTRL: u8 = 2;

pub static MODE: AtomicU8 = AtomicU8::new(MODE_RIGHT_ALT);
/// Контроллер выставляет, пока идёт запись (перехват Esc/Enter).
pub static RECORDING: AtomicBool = AtomicBool::new(false);
/// Идёт запись или обработка: плашка занята, хук не переставляем.
pub static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Запись «без рук»: Enter тоже завершает.
pub static LATCHED: AtomicBool = AtomicBool::new(false);

pub static ALLOW_INJECTED: AtomicBool = AtomicBool::new(false);
/// Метка наших собственных SendInput (Ctrl+V), чтобы хук их не считал.
pub const OWN_INPUT: usize = 0x564F58;
static TX: OnceLock<Sender<HotEvent>> = OnceLock::new();

struct Keys {
    lctrl: bool,
    rctrl: bool,
    lwin: bool,
    rwin: bool,
    ralt: bool,
    engaged: bool,
    /// Esc уже нажат: автоповтор не должен запускать вторую вставку.
    esc: bool,
}
static KEYS: Mutex<Keys> = Mutex::new(Keys { lctrl: false, rctrl: false, lwin: false, rwin: false, ralt: false, engaged: false, esc: false });

pub fn mode_from_str(s: &str) -> u8 {
    match s {
        "right_ctrl" => MODE_RIGHT_CTRL,
        "ctrl_win" => MODE_CTRL_WIN,
        _ => MODE_RIGHT_ALT,
    }
}

fn combo(mode: u8, k: &Keys) -> bool {
    match mode {
        MODE_RIGHT_ALT => k.ralt,
        MODE_RIGHT_CTRL => k.rctrl,
        MODE_CTRL_WIN => (k.lctrl || k.rctrl) && (k.lwin || k.rwin),
        _ => false,
    }
}

fn send(e: HotEvent) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(e);
    }
}

/// Пустое нажатие несуществующей клавиши, чтобы отпускание Win/Alt не открыло «Пуск» или меню окна.
fn mask_menu() {
    unsafe {
        let mut inputs: [INPUT; 2] = std::mem::zeroed();
        for (i, flags) in [0u32, KEYEVENTF_KEYUP].iter().enumerate() {
            inputs[i].r#type = INPUT_KEYBOARD;
            inputs[i].Anonymous.ki = KEYBDINPUT { wVk: 0xE8, wScan: 0, dwFlags: *flags, time: 0, dwExtraInfo: OWN_INPUT };
        }
        SendInput(2, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32);
    }
}

unsafe extern "system" fn proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
        let injected = kb.flags & LLKHF_INJECTED != 0;
        let ours = kb.dwExtraInfo == OWN_INPUT;
        if !ours && (!injected || ALLOW_INJECTED.load(Ordering::Relaxed)) {
            let vk = kb.vkCode as u16;
            let down = wparam as u32 == WM_KEYDOWN || wparam as u32 == WM_SYSKEYDOWN;
            let mut swallow = false;
            let mut mask = false;
            {
                let mut k = KEYS.lock().unwrap();
                match vk {
                    VK_LCONTROL => k.lctrl = down,
                    VK_RCONTROL => k.rctrl = down,
                    VK_LWIN => k.lwin = down,
                    VK_RWIN => k.rwin = down,
                    VK_RMENU => k.ralt = down,
                    _ => {}
                }
                let is_mod = matches!(vk, VK_LCONTROL | VK_RCONTROL | VK_LWIN | VK_RWIN | VK_RMENU | VK_LMENU | VK_LSHIFT | VK_RSHIFT);
                let mode = MODE.load(Ordering::Relaxed);
                let recording = RECORDING.load(Ordering::Relaxed);
                if down {
                    if !k.engaged && combo(mode, &k) {
                        k.engaged = true;
                        send(HotEvent::Down);
                    } else if vk == VK_ESCAPE && RECORDING.load(Ordering::Relaxed) {
                        // Зажатый Esc повторяет WM_KEYDOWN: реагируем только на первый.
                        if !k.esc {
                            send(HotEvent::Cancel);
                            swallow = true;
                        }
                        k.esc = true;
                    } else if vk == VK_RETURN && recording && LATCHED.load(Ordering::Relaxed) {
                        send(HotEvent::Enter);
                        swallow = true;
                    } else if k.engaged && !is_mod {
                        send(HotEvent::OtherKey);
                    }
                } else if vk == VK_ESCAPE {
                    k.esc = false;
                } else if k.engaged && !combo(mode, &k) {
                    k.engaged = false;
                    mask = matches!(vk, VK_LWIN | VK_RWIN | VK_RMENU);
                    send(HotEvent::Up);
                } else if matches!(vk, VK_LWIN | VK_RWIN) && recording {
                    mask = true;
                }
            }
            if mask {
                mask_menu();
            }
            if swallow {
                return 1;
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

pub fn start(tx: Sender<HotEvent>) {
    let _ = TX.set(tx);
    ALLOW_INJECTED.store(std::env::var_os("VOXLY_ALLOW_INJECTED").is_some(), Ordering::Relaxed);
    std::thread::Builder::new()
        .name("kbd-hook".into())
        .spawn(|| unsafe {
            let hmod = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
            let mut hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(proc), hmod, 0);
            if hook.is_null() {
                crate::log::log("hook: SetWindowsHookExW FAILED");
                return;
            }
            crate::log::log("hook: installed");
            // Windows молча снимает low-level hook, если система подвисла (сон, крышка, нагрузка).
            // Раз в минуту, пока не пишем, ставим его заново — Alt не «отваливается».
            SetTimer(std::ptr::null_mut(), 0, 60_000, None);
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                if msg.message == WM_TIMER && msg.hwnd.is_null() {
                    if !ACTIVE.load(Ordering::Relaxed) && !LATCHED.load(Ordering::Relaxed) {
                        let fresh = SetWindowsHookExW(WH_KEYBOARD_LL, Some(proc), hmod, 0);
                        if !fresh.is_null() {
                            UnhookWindowsHookEx(hook);
                            hook = fresh;
                        }
                    }
                    continue;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            UnhookWindowsHookEx(hook);
        })
        .expect("hook thread");
}

/// Ждём, пока пользователь отпустит модификаторы (иначе наш Ctrl+V превратится в Win+V и т.п.).
pub fn wait_modifiers_released(max_ms: u64) {
    let t0 = std::time::Instant::now();
    loop {
        let held = unsafe {
            [VK_LWIN, VK_RWIN, VK_LMENU, VK_RMENU, VK_LSHIFT, VK_RSHIFT, VK_LCONTROL, VK_RCONTROL]
                .iter()
                .any(|v| (GetAsyncKeyState(*v as i32) as u16) & 0x8000 != 0)
        };
        if !held || t0.elapsed().as_millis() as u64 > max_ms {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
