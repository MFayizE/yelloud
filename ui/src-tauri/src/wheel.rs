//! The mouse wheel over the tray icon. Windows does not tell tray icons about it, so while the
//! pointer is there, and only then, the app listens to the mouse itself.

use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::OnceLock;
use windows_sys::core::w;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL};
use windows_sys::Win32::UI::Input::{
    GetRawInputData, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE,
    RAWINPUTHEADER, RIDEV_INPUTSINK, RIDEV_REMOVE, RID_INPUT, RIM_TYPEMOUSE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, PostMessageW, RegisterClassW,
    HWND_MESSAGE, RI_MOUSE_WHEEL, WM_APP, WM_INPUT, WNDCLASSW,
};

const START: u32 = WM_APP + 1;
const STOP: u32 = WM_APP + 2;
const NOTCH: i32 = 120;

/// Gets the number of notches, up being positive, and whether small steps are wanted.
type OnScroll = Box<dyn Fn(i32, bool) + Send + Sync>;

static ON_SCROLL: OnceLock<OnScroll> = OnceLock::new();
static WINDOW: AtomicIsize = AtomicIsize::new(0);

/// Prepares listening. Nothing is listened to until [`listen`].
pub fn set_up(on_scroll: impl Fn(i32, bool) + Send + Sync + 'static) {
    if ON_SCROLL.set(Box::new(on_scroll)).is_ok() {
        std::thread::spawn(run);
    }
}

pub fn listen(on: bool) {
    let window = WINDOW.load(Ordering::Acquire);
    if window != 0 {
        unsafe { PostMessageW(window as HWND, if on { START } else { STOP }, 0, 0) };
    }
}

fn run() {
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: GetModuleHandleW(std::ptr::null()),
            lpszClassName: w!("OpenSoundBoosterWheel"),
            ..std::mem::zeroed()
        };
        RegisterClassW(&class);
        let (name, module) = (class.lpszClassName, class.hInstance);
        let (none, data) = (std::ptr::null_mut(), std::ptr::null());
        let window = CreateWindowExW(0, name, name, 0, 0, 0, 0, 0, HWND_MESSAGE, none, module, data);
        WINDOW.store(window as isize, Ordering::Release);

        let mut message = std::mem::zeroed();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
}

unsafe fn register(window: HWND, on: bool) {
    let mouse = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 2,
        dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: if on { window } else { std::ptr::null_mut() },
    };
    RegisterRawInputDevices(&mouse, 1, std::mem::size_of::<RAWINPUTDEVICE>() as u32);
}

unsafe fn wheel_of(input: HRAWINPUT) -> Option<i32> {
    let mut raw: RAWINPUT = std::mem::zeroed();
    let mut size = std::mem::size_of::<RAWINPUT>() as u32;
    let header = std::mem::size_of::<RAWINPUTHEADER>() as u32;
    let to = &mut raw as *mut _ as *mut _;
    if GetRawInputData(input, RID_INPUT, to, &mut size, header) == u32::MAX
        || raw.header.dwType != RIM_TYPEMOUSE
    {
        return None;
    }
    let buttons = raw.data.mouse.Anonymous.Anonymous;
    let is_wheel = buttons.usButtonFlags as u32 & RI_MOUSE_WHEEL != 0;
    is_wheel.then_some(buttons.usButtonData as i16 as i32)
}

unsafe extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    /// Precise touchpads and wheels report parts of a notch.
    static REST: AtomicIsize = AtomicIsize::new(0);
    match message {
        START | STOP => {
            REST.store(0, Ordering::Relaxed);
            register(window, message == START);
            return 0;
        }
        WM_INPUT => {
            if let Some(turned) = wheel_of(l as HRAWINPUT) {
                let total = REST.load(Ordering::Relaxed) as i32 + turned;
                REST.store((total % NOTCH) as isize, Ordering::Relaxed);
                if let (Some(on_scroll), true) = (ON_SCROLL.get(), total.abs() >= NOTCH) {
                    on_scroll(total / NOTCH, GetAsyncKeyState(VK_CONTROL as i32) < 0);
                }
            }
        }
        _ => {}
    }
    DefWindowProcW(window, message, w, l)
}
