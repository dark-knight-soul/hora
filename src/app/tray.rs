// Значок в трее: подсказка и всплывающие уведомления.
use super::App;
use crate::msg::WM_TRAY;
use crate::util;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{Shell_NotifyIconW, NOTIFYICONDATAW, NOTIFY_ICON_MESSAGE};
use windows_sys::Win32::UI::Shell::{NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_MODIFY};
use windows_sys::Win32::UI::WindowsAndMessaging::LoadIconW;

/// Последнее уведомление в трее — о падении (щелчок откроет отчёт, а не настройки).
pub(crate) static CRASH_BALLOON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Добавить, обновить или убрать значок в трее окна hwnd (msg — NIM_ADD / NIM_MODIFY / NIM_DELETE); tip — подсказка.
/// Состояние программы для этого не нужно — только окно. Поэтому убрать значок при выходе можно всегда,
/// даже если состояние в этот миг занято (иначе значок-«призрак» остался бы в трее).
pub(crate) fn tray_icon(hwnd: HWND, msg: NOTIFY_ICON_MESSAGE, tip: &str) {
    // SAFETY: NOTIFYICONDATAW — числа, описатели и массивы символов, нулевое заполнение для неё допустимо.
    // Shell_NotifyIconW читает структуру только во время вызова. Значок с номером 1 зашит в сам exe
    // (GetModuleHandleW(null) — модуль нашей программы); `1 as _` — это номер ресурса, а не адрес.
    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = LoadIconW(GetModuleHandleW(std::ptr::null()), 1 as _);
        util::copy_to_buf(&mut nid.szTip, tip);
        Shell_NotifyIconW(msg, &nid);
    }
}

impl App {
    /// Добавить, обновить или убрать значок в трее (msg — NIM_ADD / NIM_MODIFY / NIM_DELETE); tip — подсказка.
    pub(crate) fn tray(&self, msg: NOTIFY_ICON_MESSAGE, tip: &str) {
        tray_icon(self.hwnd, msg, tip);
    }

    /// Всплывающее уведомление у значка в трее.
    pub(crate) fn balloon(&self, title: &str, text: &str) {
        // SAFETY: как в `tray` — структура из чисел и массивов символов, нужна только на время вызова.
        unsafe {
            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = self.hwnd;
            nid.uID = 1;
            nid.uFlags = NIF_INFO;
            nid.dwInfoFlags = NIIF_INFO;
            util::copy_to_buf(&mut nid.szInfoTitle, title);
            util::copy_to_buf(&mut nid.szInfo, text);
            Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub(crate) fn set_tip(&self, tip: &str) {
        self.tray(NIM_MODIFY, tip);
    }
}
