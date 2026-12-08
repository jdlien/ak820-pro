//! The app's two dialogs and opening things: an update's offer (a task
//! dialog with its notes, installing on a click, as Sparkle asks on the Mac)
//! and the shell's open for the log and the help page.

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Controls::{
    TaskDialogIndirect, TASKDIALOGCONFIG, TASKDIALOG_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION, TDF_POSITION_RELATIVE_TO_WINDOW,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// "Version X is ready": the notes, Install or Later. True for Install.
pub fn confirm_update(owner: Option<HWND>, version: &str, notes: &str) -> bool {
    let main = wide(&format!("AK820 Agent {version} is ready to install"));
    let notes = notes.trim();
    let content = wide(&if notes.is_empty() {
        "AK820 Agent closes, updates and opens again. The agent keeps running meanwhile.".to_string()
    } else {
        format!("{notes}\n\nAK820 Agent closes, updates and opens again. The agent keeps running meanwhile.")
    });
    let install = wide("Install and restart");
    let later = wide("Later");
    let buttons = [
        TASKDIALOG_BUTTON { nButtonID: 100, pszButtonText: PCWSTR(install.as_ptr()) },
        TASKDIALOG_BUTTON { nButtonID: 101, pszButtonText: PCWSTR(later.as_ptr()) },
    ];
    let cfg = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner.unwrap_or_default(),
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW,
        pszWindowTitle: w!("AK820 Agent"),
        pszMainInstruction: PCWSTR(main.as_ptr()),
        pszContent: PCWSTR(content.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: 100,
        ..Default::default()
    };
    let mut pressed = 0i32;
    let r = unsafe { TaskDialogIndirect(&cfg, Some(&mut pressed), None, None) };
    r.is_ok() && pressed == 100
}

/// A plain message (the weekly check's errors are logged, not shown).
pub fn info(owner: Option<HWND>, title: &str, text: &str) {
    let main = wide(title);
    let content = wide(text);
    let cfg = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner.unwrap_or_default(),
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION,
        pszWindowTitle: w!("AK820 Agent"),
        pszMainInstruction: PCWSTR(main.as_ptr()),
        pszContent: PCWSTR(content.as_ptr()),
        ..Default::default()
    };
    unsafe {
        let _ = TaskDialogIndirect(&cfg, None, None, None);
    }
}

/// Open a file or a URL with the shell.
pub fn open(target: &str) {
    let t = wide(target);
    unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(t.as_ptr()), None, None, SW_SHOWNORMAL);
    }
}
