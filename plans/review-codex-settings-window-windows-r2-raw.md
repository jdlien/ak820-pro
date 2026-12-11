**Verdict: READY for the next Windows release under your stated bar.**

1. **Profile actions retaining the clicked side: AGREED — fixed.**  
   [settings_window.rs:965](/C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/settings_window.rs:965) captures `Shown` before either the menu or confirmation; Save as New and Reset also capture their side before opening dialogs. [kb_settings.rs:185](/C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/kb_settings.rs:185) sends that supplied side unchanged. In the original trigger—click Save on Windows, flip to Mac during confirmation, then Replace—the request still names Windows. The existing protocol refuses the mismatch instead of saving Mac’s settings over the profile ([settings.rs:645](/C:/Users/jdlien/code/ak820-pro/ak820-agent/src/settings.rs:645)).

2. **Failed-save warning surviving a pending quit: AGREED — fixed.**  
   [settings_window.rs:1295](/C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/settings_window.rs:1295) sets `WARNING` before entering the modal warning, clears it only after the dialog returns, and then posts the owner refresh when idle. Both close paths consult the combined `busy()` guard ([app.rs:755](/C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:755), including `close_if_due()` immediately below). An already-queued refresh dispatched inside the warning therefore cannot complete the pending quit.

3. **Low-integrity pipe impostor: AGREED — fixed.**  
   [identity.rs:300](/C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/identity.rs:300) reads the object’s mandatory label. After checking ownership, [settings_pipe.rs:272](/C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/settings_pipe.rs:272) closes and refuses the connection for a label below medium or a query error, before returning a usable client. The original low-integrity impostor no longer receives settings requests. The added test covers low-label rejection and ordinary-pipe acceptance ([settings_pipe.rs:376](/C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/settings_pipe.rs:376)).

**New must-fixes in `7019d94`: none. New should-fixes: none.**

Both previous should-fixes are also addressed: installation aborts if settings remain busy after 30 seconds ([app.rs:560](/C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:560)), and worker-spawn failure follows the normal completion path ([settings_window.rs:185](/C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/settings_window.rs:185)).

Static review only: process execution remained unavailable, so I inspected both commits through repository-local Git objects and verified the five changed source files match `7019d94`. No tests were run or files changed. This round found no serious issue warranting another round.