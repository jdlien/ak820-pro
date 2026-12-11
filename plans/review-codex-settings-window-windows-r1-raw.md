**Verdict: NOT READY.**

Three must-fixes meet your bar:

1. **Profile dialogs can save the other side’s settings.** [settings_window.rs:1015](/C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/settings_window.rs:1015), [kb_settings.rs:178](/C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/kb_settings.rs:178).

   Trigger: (1) On Windows, change settings and click Save for a profile. (2) Leave the confirmation open. (3) Flip to Mac and wait for the one-second poll. (4) Confirm Replace.

   The dialog captures the profile’s CRC before opening, but `profile()` takes `self.side` **after** confirmation. Polling updates that side meanwhile. The request therefore legitimately passes the Mac-side guard and overwrites the selected profile with Mac’s current settings. Reset and Save as New have the same side-binding problem.

   Capture the side alongside the CRC before opening the dialog, and preserve it through confirmation.

2. **Closing the app can dismiss the failed-save warning automatically.** [settings_window.rs:1273](/C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/settings_window.rs:1273), [app.rs:765](/C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:765).

   Trigger: (1) Change screen brightness in wired mode. (2) Unplug before its deferred save and leave the keyboard disconnected. (3) Close the main app.

   The closing flush fails. Its completion clears busy and posts `WM_APP_REFRESH` **before** opening `warn()`. The warning’s modal loop dispatches that refresh; `close_if_due()` destroys the main window and its owned warning. The user gets no lasting notice that the change was not saved.

   Keep quitting blocked until the failure warning is acknowledged. Moving the posted refresh alone is insufficient if another refresh is already queued.

3. **The client’s owner-only check accepts a low-integrity impostor.** [settings_pipe.rs:260](/C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/settings_pipe.rs:260), [identity.rs:276](/C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/identity.rs:276).

   Trigger: (1) The background agent is switched off. (2) A malicious process confined at low integrity creates the predictable pipe name, owned by its unchanged user SID, allowing that user access. (3) The user opens Settings. (4) The impostor supplies a plausible description and acknowledges subsequent changes.

   Lowering integrity does not change the user SID. The owner check passes, and a medium-integrity client can write to the lower-integrity pipe. The sandboxed process receives the user’s setting changes and can report success while discarding them. `FIRST_PIPE_INSTANCE` protects an existing listener, not this agent-off interval.

   Authenticate the server’s integrity as well as its user before sending requests.

Should-fixes:

- [app.rs:558](/C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:558): After **15 seconds**, update handoff proceeds even if settings remain busy; defer installation on timeout—ordinary short requests usually conceal this.
- [settings_window.rs:183](/C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/settings_window.rs:183): Worker-spawn failure discards `done()`’s effect and does not drain remaining work; resource exhaustion makes this exceptional.

This was a static review. Process execution was unavailable, so I inspected the three commits through repository-local Git objects; I did not run binaries or hardware tests. No files were changed.