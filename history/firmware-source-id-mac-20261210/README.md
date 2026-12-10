# The Mac's requests name their keyboard (2026-12-10, 09:20-09:22)

Windows' requests carry `source_id`, the keyboard the window showed, by its
registry entry (`c3c39c2`). The agent checks it under the board lock,
before anything is claimed or opened. A keyboard unplugged and another put
in at that port since isn't it, whatever its build. The Mac app now sends
it too: `FirmwareUpdater.keyboardIdentity()` reads the keyboard's location
and IORegistry entry ID, as the agent's own USB snapshot does
(`platform/macos/discovery.rs`, `usb_devices`). If any of the keyboards
can't be read, there is no identity, so one alone is never assumed.

**Passed**, on white with the installed release agent 0.6.2 (which has the
check):
- `AK820 Agent --test-keyboard-identity` (from the build, a test route)
  printed `location 51589632 id 4518973949`. `ioreg` showed the same: the
  keyboard at 51589632, `id 0x10d5a11fd` = 4518973949.
- A request with that ID and a feed signed with the tests' key
  (`../firmware-f2-white-20261209/agent-request.sh`, now taking a
  `SOURCE_ID`) passed the check and was claimed. It stopped at `verified`
  (the release key), nothing flashed.
- The same request with the ID plus one was refused before the claim: "the
  keyboard at that USB port isn't the one the window showed (it was
  unplugged or replaced since): nothing was opened". No transaction
  directory was made.

`run.log` is both runs. Not done on the Mac: Windows' second check, after the
open, that the handle opened is that device (`#[cfg(windows)]` in
`firmware/agent.rs`). The Mac would need the HID device's USB parent from the
open handle. The check before the claim covers the window-to-agent gap that
codex raised.
