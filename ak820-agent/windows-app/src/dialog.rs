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

/// A question before something the keyboard's menu also asks first
/// (overwriting or deleting a profile, Reset settings): `action` or Cancel.
/// True for `action`.
pub fn confirm(owner: Option<HWND>, question: &str, detail: &str, action: &str) -> bool {
    use windows::Win32::UI::Controls::TDCBF_CANCEL_BUTTON;
    let main = wide(question);
    let content = wide(detail);
    let act = wide(action);
    let buttons = [TASKDIALOG_BUTTON { nButtonID: 100, pszButtonText: PCWSTR(act.as_ptr()) }];
    let cfg = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner.unwrap_or_default(),
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW,
        dwCommonButtons: TDCBF_CANCEL_BUTTON,
        pszWindowTitle: w!("Keyboard Settings"),
        pszMainInstruction: PCWSTR(main.as_ptr()),
        pszContent: if detail.is_empty() { PCWSTR::null() } else { PCWSTR(content.as_ptr()) },
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        // Cancel by default: a stray Enter never overwrites or deletes.
        nDefaultButton: 2, // IDCANCEL
        ..Default::default()
    };
    let mut pressed = 0i32;
    let r = unsafe { TaskDialogIndirect(&cfg, Some(&mut pressed), None, None) };
    r.is_ok() && pressed == 100
}

/// A warning with no question (the closing save failed).
pub fn warn(owner: Option<HWND>, title: &str, text: &str) {
    use windows::Win32::UI::Controls::TD_WARNING_ICON;
    let main = wide(title);
    let content = wide(text);
    let cfg = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner.unwrap_or_default(),
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION,
        pszWindowTitle: w!("Keyboard Settings"),
        pszMainInstruction: PCWSTR(main.as_ptr()),
        pszContent: PCWSTR(content.as_ptr()),
        Anonymous1: windows::Win32::UI::Controls::TASKDIALOGCONFIG_0 { pszMainIcon: TD_WARNING_ICON },
        ..Default::default()
    };
    unsafe {
        let _ = TaskDialogIndirect(&cfg, None, None, None);
    }
}

/// A profile's name asked for: a small dialog with the question, a text
/// field (filtered as typed to what the keyboard's screen shows: up to 12
/// plain ASCII characters), `action` and Cancel. None when cancelled.
pub fn ask_name(owner: Option<HWND>, title: &str, message: &str, initial: &str, action: &str) -> Option<String> {
    use windows::Win32::UI::WindowsAndMessaging::{DialogBoxIndirectParamW, DLGTEMPLATE};
    let template = name_template(title, message, action);
    let mut state = NameState { text: crate::kb_settings::keyboard_name(initial), done: false };
    let hinst = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None) }.ok().map(|m| windows::Win32::Foundation::HINSTANCE(m.0));
    let r = unsafe {
        DialogBoxIndirectParamW(
            hinst,
            template.as_ptr() as *const DLGTEMPLATE,
            owner,
            Some(name_proc),
            windows::Win32::Foundation::LPARAM(&mut state as *mut NameState as isize),
        )
    };
    (r == 1 && state.done).then_some(state.text)
}

struct NameState {
    text: String,
    done: bool,
}

const ID_EDIT: i32 = 1001;

/// The dialog's template in memory: the caption, the message, the field,
/// and the two buttons, in dialog units, Segoe UI 9.
fn name_template(title: &str, message: &str, action: &str) -> Vec<u16> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let mut t: Vec<u16> = Vec::new();
    let push32 = |t: &mut Vec<u16>, v: u32| {
        t.push(v as u16);
        t.push((v >> 16) as u16);
    };
    let push_str = |t: &mut Vec<u16>, s: &str| t.extend(s.encode_utf16().chain(Some(0)));
    let align = |t: &mut Vec<u16>| {
        if t.len() % 2 == 1 {
            t.push(0);
        }
    };
    let style = (WS_POPUP | WS_CAPTION | WS_SYSMENU).0 | (DS_MODALFRAME | DS_SETFONT | DS_CENTER) as u32;
    push32(&mut t, style);
    push32(&mut t, 0);
    t.push(4); // items
    for v in [0i16, 0, 250, 86] {
        t.push(v as u16);
    }
    t.push(0); // no menu
    t.push(0); // the default class
    push_str(&mut t, title);
    t.push(9);
    push_str(&mut t, "Segoe UI");
    let item = |t: &mut Vec<u16>, style: u32, x: i16, y: i16, cx: i16, cy: i16, id: u16, class: u16, text: &str| {
        align(t);
        push32(t, style | WS_CHILD.0 | WS_VISIBLE.0);
        push32(t, 0);
        for v in [x, y, cx, cy] {
            t.push(v as u16);
        }
        t.push(id);
        t.push(0xFFFF);
        t.push(class);
        push_str(t, text);
        t.push(0); // no creation data
    };
    item(&mut t, 0, 8, 8, 234, 30, 0xFFFF, 0x0082, message); // static
    item(&mut t, (WS_BORDER | WS_TABSTOP).0 | ES_AUTOHSCROLL as u32, 8, 42, 234, 14, ID_EDIT as u16, 0x0081, ""); // edit
    item(&mut t, WS_TABSTOP.0 | BS_DEFPUSHBUTTON as u32, 138, 64, 50, 14, 1, 0x0080, action); // IDOK
    item(&mut t, WS_TABSTOP.0 | BS_PUSHBUTTON as u32, 192, 64, 50, 14, 2, 0x0080, "Cancel"); // IDCANCEL
    t
}

unsafe extern "system" fn name_proc(dlg: HWND, msg: u32, wparam: windows::Win32::Foundation::WPARAM, lparam: windows::Win32::Foundation::LPARAM) -> isize {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::*;
    const STATE: PCWSTR = w!("ak820.name");
    let edit = || unsafe { GetDlgItem(Some(dlg), ID_EDIT) }.ok();
    let read = || -> String {
        let Some(e) = edit() else { return String::new() };
        let mut buf = [0u16; 256];
        let n = unsafe { GetWindowTextW(e, &mut buf) }.max(0) as usize;
        String::from_utf16_lossy(&buf[..n])
    };
    match msg {
        WM_INITDIALOG => {
            unsafe { SetPropW(dlg, STATE, Some(windows::Win32::Foundation::HANDLE(lparam.0 as *mut _))).ok() };
            let state = unsafe { &*(lparam.0 as *const NameState) };
            if let Some(e) = edit() {
                let w = wide(&state.text);
                unsafe {
                    let _ = SetWindowTextW(e, PCWSTR(w.as_ptr()));
                    SendMessageW(e, windows::Win32::UI::Controls::EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(e));
                }
            }
            0 // the focus is set
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            if id == ID_EDIT && code == EN_CHANGE {
                // What the keyboard can't show never stays in the field.
                let now = read();
                let kept = crate::kb_settings::keyboard_name(&now);
                if kept != now {
                    if let Some(e) = edit() {
                        let w = wide(&kept);
                        unsafe {
                            let _ = SetWindowTextW(e, PCWSTR(w.as_ptr()));
                            SendMessageW(e, windows::Win32::UI::Controls::EM_SETSEL, Some(WPARAM(kept.len())), Some(LPARAM(kept.len() as isize)));
                        }
                    }
                }
                return 1;
            }
            if id == 1 || id == 2 {
                let p = unsafe { GetPropW(dlg, STATE) };
                if id == 1 && !p.is_invalid() {
                    let state = unsafe { &mut *(p.0 as *mut NameState) };
                    state.text = crate::kb_settings::keyboard_name(&read());
                    state.done = true;
                }
                unsafe {
                    let _ = RemovePropW(dlg, STATE);
                    let _ = EndDialog(dlg, if id == 1 { 1 } else { 0 });
                }
                return 1;
            }
            0
        }
        _ => 0,
    }
}
