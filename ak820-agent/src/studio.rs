//! Interactive editor operations. Only the explicitly requested animation
//! slot is writable here. The unattended Agent's flash module stays read-only.
use crate::hid::exchange::Wire;
use crate::firmware::via_rw;
use std::path::Path;
use std::time::{Duration, Instant};

pub const ANIMATION_BASE: u32 = 0x54_0000;
pub const FRAME_BYTES: usize = 128 * 128 * 2;
pub const HEADER_BYTES: usize = 256;
pub const MAX_FRAMES: usize = 243;
const SECTOR: usize = 4096;

pub fn sync_requested() -> bool {
    std::fs::remove_file(crate::platform::fw::state_dir().join("sync-request")).is_ok()
}

fn launch_editor(kind: &str) -> Result<(),String> {
    use std::path::PathBuf;
    use std::process::Command;
    let cli=std::env::current_exe().map_err(|e|e.to_string())?;
    let parent=cli.parent().ok_or("No Agent installation directory")?;
    let mut candidates: Vec<PathBuf>=Vec::new();
    #[cfg(windows)]
    candidates.push(parent.join("editor/AK820 Agent Editor.exe"));
    #[cfg(target_os="linux")]
    {
        candidates.push(PathBuf::from("/usr/lib/ak820-agent/editor/AK820 Agent Editor"));
        candidates.push(parent.join("../editor/AK820 Agent Editor"));
    }
    #[cfg(target_os="macos")]
    {
        let bundled=parent.join("../Resources/Editor/AK820 Agent Editor.app");
        let sibling=parent.join("../../../AK820 Agent Editor.app");
        for app in [bundled,sibling] {
            if app.is_dir() {
                Command::new("/usr/bin/open").arg("-n").arg(app).args(["--args",&format!("--editor={kind}")]).spawn().map_err(|e|e.to_string())?;
                return Ok(());
            }
        }
    }
    for executable in candidates {
        if executable.is_file() {
            let mut command = Command::new(executable);
            // Set this before Chromium initializes. Changing the switch inside
            // Electron's main script is too late for some Wayland sessions.
            #[cfg(target_os = "linux")]
            command.arg("--ozone-platform=x11");
            spawn_editor(&mut command, kind, &cli)?;
            return Ok(());
        }
    }
    let desktop=PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("desktop");
    let electron=desktop.join("node_modules/electron/dist");
    #[cfg(windows)] let electron=electron.join("electron.exe");
    #[cfg(target_os="linux")] let electron=electron.join("electron");
    #[cfg(target_os="macos")] let electron=electron.join("Electron.app/Contents/MacOS/Electron");
    if electron.is_file() {
        let mut command = Command::new(electron);
        #[cfg(target_os = "linux")]
        command.arg("--ozone-platform=x11");
        command.arg(desktop);
        spawn_editor(&mut command, kind, &cli)?;
        return Ok(());
    }
    Err("Install the package containing AK820 Agent Editor, or run npm ci && npm run build in desktop/ for a source checkout.".into())
}

fn spawn_editor(command: &mut std::process::Command, kind: &str, cli: &Path) -> Result<(), String> {
    use std::process::Stdio;
    command.arg(format!("--editor={kind}"))
        .env("AK820_CLI", cli)
        .env_remove("ELECTRON_RUN_AS_NODE")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| error.to_string())?;
    Ok(())
}

pub fn control(wire: &impl Wire, operation: u8) -> Result<[u8; 32], String> {
    editor_request(wire, operation, &[])
}

fn editor_request(wire: &impl Wire, operation: u8, args: &[u8]) -> Result<[u8; 32], String> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NONCE: AtomicU32 = AtomicU32::new(0);
    let nonce = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?.as_nanos() as u32)
        .wrapping_add(NONCE.fetch_add(1, Ordering::Relaxed));
    let mut request = vec![7, 0x15, operation];
    request.extend_from_slice(&nonce.to_le_bytes());
    request.extend_from_slice(args);
    let reply = via_rw::xfer_on(wire, &request, 7, via_rw::BUDGET)
        .map_err(|_| "This keyboard firmware does not support the Studio editor protocol. Install the matching Studio firmware before uploading.".to_string())?;
    if reply[7] != 1 || reply[8] > 2 { return Err("Unrecognized Studio editor response.".into()); }
    if reply[8] != 0 && !(operation == 6 && reply[8] == 1) { return Err("The keyboard could not complete the editor request. Close its onboard menu and try again.".into()); }
    Ok(reply)
}

pub const SCENE_BYTES: usize = 384;
pub const SCENE_BASE: u32 = 0xd1_0000;

fn animation_read(wire: &impl Wire, at: usize, len: usize) -> Result<Vec<u8>, String> {
    let mut packet=address(at as u32).to_vec();packet.push(len as u8);
    let until=Instant::now()+Duration::from_secs(3);
    loop {
        let reply=editor_request(wire,6,&packet)?;
        if reply[8]==0 {
            if reply[9] as usize!=len { return Err("Incomplete animation readback.".into()); }
            return Ok(reply[11..11+len].to_vec());
        }
        if Instant::now()>=until { return Err("The display stayed busy while reading its animation.".into()); }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn download(wire: &impl Wire, mut progress: impl FnMut(usize,usize)->Result<(),String>) -> Result<Vec<u8>,String> {
    if control(wire,1)?[10]&8==0 { return Err("This firmware cannot read back the stored animation.".into()); }
    let mut data=Vec::with_capacity(HEADER_BYTES);
    for at in (0..HEADER_BYTES).step_by(21) { data.extend(animation_read(wire,at,(HEADER_BYTES-at).min(21))?); }
    let count=data[0] as usize;
    if count==0 || count>MAX_FRAMES { return Err("The keyboard has no stored animation.".into()); }
    let total=HEADER_BYTES+count*FRAME_BYTES;
    data.reserve(total-HEADER_BYTES);
    for at in (HEADER_BYTES..total).step_by(21) {
        progress(at,total)?;
        data.extend(animation_read(wire,at,(total-at).min(21))?);
    }
    if &data[244..248]==b"STGI" && (crc32(&data[HEADER_BYTES..])!=u32::from_le_bytes(data[248..252].try_into().unwrap()) ||
        crc32(&data[..252])!=u32::from_le_bytes(data[252..256].try_into().unwrap())) {
        return Err("The stored animation does not match its saved checksum.".into());
    }
    progress(total,total)?;
    Ok(data)
}

fn scene_checksum(bytes: &[u8]) -> u32 {
    let mut copy = bytes.to_vec();
    copy[20..24].fill(0);
    crc32(&copy)
}

pub fn validate_scene(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() != SCENE_BYTES || &bytes[..8] != b"AKSTUD01" || bytes[8] != 1 ||
        !(1..=2).contains(&bytes[9]) || !(1..=5).contains(&bytes[11]) || bytes[12] > 3 ||
        bytes[13] > 8 || bytes[15] > 1 || !(1..=20).contains(&bytes[14]) ||
        bytes[291..372].iter().any(|effect| *effect > 9) ||
        scene_checksum(bytes) != u32::from_le_bytes(bytes[20..24].try_into().unwrap()) {
        return Err("Invalid lighting scene. No keyboard storage was changed.".into());
    }
    Ok(())
}

fn read_scene(wire: &impl Wire) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::with_capacity(SCENE_BYTES);
    for offset in (0..SCENE_BYTES).step_by(23) {
        let reply = editor_request(wire, 4, &(offset as u16).to_le_bytes())?;
        bytes.extend_from_slice(&reply[9..9+(SCENE_BYTES-offset).min(23)]);
    }
    Ok(bytes)
}

pub fn save_scene(wire: &impl Wire, bytes: &[u8]) -> Result<u32, String> {
    validate_scene(bytes)?;
    let before = control(wire, 1)?;
    if before[10] & 2 == 0 { return Err("The keyboard firmware does not support saved custom lighting scenes.".into()); }
    if before[18] != 0 { return Err("The keyboard reported a settings storage failure.".into()); }
    let old = read_scene(wire)?;
    let previous = u32::from_le_bytes(before[12..16].try_into().unwrap());
    if before[16] != 0 && before[17] != 0 && old[..16] == bytes[..16] && old[24..] == bytes[24..] {
        return Ok(previous);
    }
    let generation = previous.wrapping_add(1);
    let mut scene = bytes.to_vec();
    scene[16..20].copy_from_slice(&generation.to_le_bytes());
    scene[20..24].fill(0);
    let checksum = crc32(&scene);
    scene[20..24].copy_from_slice(&checksum.to_le_bytes());
    let bank = (generation & 1) as u8;
    let base = SCENE_BASE + u32::from(bank)*4096;
    if before[9] != 0 { control(wire, 2)?; }
    let result = (|| {
        flash(wire, 2, &address(base))?;
        write_bytes(wire, base, &scene, &mut |_| Ok(()))?;
        editor_request(wire, 5, &[bank])?;
        let until = Instant::now() + Duration::from_secs(6);
        loop {
            std::thread::sleep(Duration::from_millis(50));
            let after = control(wire, 1)?;
            if after[18] != 0 || after[20] != 0 { return Err("The keyboard could not load or persist the lighting scene.".into()); }
            if after[19] == 0 && u32::from_le_bytes(after[12..16].try_into().unwrap()) == generation && after[16] == 1 && after[17] == 1 {
                if read_scene(wire)? != scene { return Err("The keyboard's lighting readback differs from the saved scene.".into()); }
                return Ok(generation);
            }
            if Instant::now() >= until { return Err("The keyboard did not confirm the saved lighting scene.".into()); }
        }
    })();
    if before[9] != 0 { let _ = control(wire, 3); }
    result
}

pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 { crc = (crc >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(crc & 1)); }
    }
    !crc
}

pub fn validate_animation(bytes: &[u8]) -> Result<usize, String> {
    let frames = bytes.first().copied().unwrap_or(0) as usize;
    if frames == 0 || frames > MAX_FRAMES || bytes.len() != HEADER_BYTES + frames * FRAME_BYTES {
        return Err("Expected a 128 × 128 RGB565 animation with 1–243 complete frames.".into());
    }
    if &bytes[244..248] == b"STGI" && (crc32(&bytes[HEADER_BYTES..]) != u32::from_le_bytes(bytes[248..252].try_into().unwrap()) ||
        crc32(&bytes[..252]) != u32::from_le_bytes(bytes[252..256].try_into().unwrap())) {
        return Err("Invalid animation checksum. No keyboard storage was changed.".into());
    }
    Ok(frames)
}

fn address(addr: u32) -> [u8; 3] { [(addr >> 16) as u8, (addr >> 8) as u8, addr as u8] }

/// FS_BUSY means the chip consumed nothing. An I/O error or missing answer
/// never causes a retry of a possibly accepted data packet.
fn flash(wire: &impl Wire, command: u8, args: &[u8]) -> Result<[u8; 32], String> {
    let mut request = vec![0x07, 0x11, command];
    request.extend_from_slice(args);
    let end = Instant::now() + Duration::from_secs(3);
    loop {
        let reply = via_rw::xfer_on(wire, &request, 3, via_rw::BUDGET).map_err(|e| e.to_string())?;
        match reply[3] {
            0 | 4 => return Ok(reply),
            1 if Instant::now() < end => std::thread::sleep(Duration::from_millis(2)),
            1 => return Err("The keyboard's flash stayed busy for three seconds.".into()),
            2 => return Err("The keyboard refused the image write. Stop screen animation before uploading.".into()),
            other => return Err(format!("The keyboard rejected flash command {command:02x} (status {other}).")),
        }
    }
}

fn device_crc(wire: &impl Wire, at: u32, len: usize) -> Result<u32, String> {
    let mut args = address(at).to_vec();
    args.extend_from_slice(&address(len as u32));
    let mut reply = flash(wire, 6, &args)?;
    while reply[3] == 4 { reply = flash(wire, 9, &[])?; }
    Ok(u32::from_be_bytes(reply[4..8].try_into().unwrap()))
}

fn write_bytes(wire: &impl Wire, at: u32, bytes: &[u8], progress: &mut impl FnMut(usize) -> Result<(), String>) -> Result<(), String> {
    flash(wire, 3, &address(at))?;
    let mut sent = 0;
    for chunk in bytes.chunks(28) {
        progress(sent)?;
        let mut args = Vec::with_capacity(29);
        args.push(chunk.len() as u8);
        args.extend_from_slice(chunk);
        flash(wire, 4, &args)?;
        sent += chunk.len();
    }
    flash(wire, 5, &[])?;
    progress(sent)?;
    let got = device_crc(wire, at, bytes.len())?;
    if got != crc32(bytes) { return Err(format!("Image verification failed (device CRC {got:08x}).")); }
    Ok(())
}

/// Program frames and verify them before publishing their header. Interrupted
/// uploads leave an erased header, which the player treats as an empty slot.
pub fn upload(wire: &impl Wire, bytes: &[u8], mut progress: impl FnMut(&str, usize, usize) -> Result<(), String>) -> Result<(), String> {
    validate_animation(bytes)?;
    progress("preparing", 0, bytes.len())?;
    let result = (|| {
        flash(wire, 8, &[1])?;
        let sectors = bytes.len().div_ceil(SECTOR);
        for i in 0..sectors {
            progress("erasing", i, sectors)?;
            flash(wire, 2, &address(ANIMATION_BASE + (i * SECTOR) as u32))?;
        }
        write_bytes(wire, ANIMATION_BASE + HEADER_BYTES as u32, &bytes[HEADER_BYTES..], &mut |done| {
            progress("uploading", done, bytes.len() - HEADER_BYTES)
        })?;
        progress("verifying", bytes.len() - HEADER_BYTES, bytes.len())?;
        progress("committing", bytes.len() - HEADER_BYTES, bytes.len())?;
        write_bytes(wire, ANIMATION_BASE, &bytes[..HEADER_BYTES], &mut |_| Ok(()))?;
        if device_crc(wire, ANIMATION_BASE, bytes.len())? != crc32(bytes) {
            return Err("The keyboard's complete image checksum differs from the uploaded file.".into());
        }
        Ok(())
    })();
    let relock = flash(wire, 8, &[0]).map(|_| ());
    match (result, relock) {
        (Err(error), _) => Err(error),
        (Ok(()), Err(error)) => Err(format!("Image verified, but the flash could not be relocked: {error}")),
        (Ok(()), Ok(())) => progress("done", bytes.len(), bytes.len()),
    }
}

pub fn cli(args: &[String]) -> std::process::ExitCode {
    const USAGE: &str = "ak820 studio state | identify | settings | vivid-ripples | lighting SCENE_FILE | gui [lighting|gif] | upload FILE [--cancel FILE] | download FILE [--cancel FILE]";
    let result = (|| -> Result<(), String> {
        match args.first().map(String::as_str) {
            None | Some("--help" | "help") => println!("{USAGE}"),
            Some("gui") if args.len()==1 => launch_editor("lighting")?,
            Some("gui") if args.len()==2 && ["lighting","gif"].contains(&args[1].as_str()) => launch_editor(&args[1])?,
            Some("state") if args.len() == 1 => {
                let path = crate::platform::fw::state_dir().join("ak820-agent.status");
                let state: std::collections::BTreeMap<_,_> = crate::status::read(&path).unwrap_or_default().into_iter().collect();
                let agent_running = crate::platform::fw::no_agent_running(false).is_err();
                // The known earlier fork supports the fixed palette command, but
                // predates scenes and GIFs. Other builds are checked on demand
                // by each hardware command, never by opening the editor.
                let fixed_ripples = agent_running
                    && state.get("board").is_some_and(|value| value == "present")
                    && matches!(state.get("health_build_token").map(String::as_str), Some("0x2cb5521c" | "0xdb712eae"));
                println!("{}", serde_json::json!({
                    "usbLocations": crate::platform::fw::listed(),
                    "agentRunning": agent_running,
                    "status": state,
                    "fixedRipples": fixed_ripples,
                }));
            }
            Some("vivid-ripples") if args.len() == 1 => crate::firmware::cli::save_vivid_ripples()?,
            Some("sync") if args.len() == 1 => {
                if crate::platform::fw::no_agent_running(false).is_ok() { return Err("Turn AK820 Agent on before requesting a clock sync.".into()); }
                let root = crate::platform::fw::state_dir();
                std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
                std::fs::write(root.join("sync-request"),[]).map_err(|e| e.to_string())?;
                println!("{}",serde_json::json!({"requested":true}));
            }
            Some("frames") if args.len() == 1 => {
                use std::io::{BufRead,Read,Write};
                let input = std::io::stdin();
                let result: Result<(), String> = (|| {
                    let mut reader = input.lock();
                    loop {
                        let mut line = Vec::new();
                        let size = (&mut reader).take(8193).read_until(b'\n',&mut line).map_err(|e|e.to_string())?;
                        if size == 0 { break; }
                        if size > 8192 || line.last() != Some(&b'\n') { return Err("Invalid audio frame size.".into()); }
                        let colors: Vec<[u8;3]> = serde_json::from_slice(&line).map_err(|e|e.to_string())?;
                        if colors.len()!=81 { return Err("An audio frame needs exactly 81 RGB values.".into()); }
                        // Release between complete frames so the background Agent
                        // can still publish media and run its clock transaction.
                        let _lock = crate::firmware::cli::board_lock()?;
                        let (_, dev, _) = crate::firmware::cli::the_keyboard()?;
                        if control(&dev,1)?[10]&4 == 0 { return Err("This firmware does not accept live audio frames.".into()); }
                        control(&dev,10)?;
                        for (offset,chunk) in colors.chunks(7).enumerate() {
                            let mut packet=vec![(offset*7) as u8,chunk.len() as u8];
                            for rgb in chunk { packet.extend_from_slice(rgb); }
                            editor_request(&dev,11,&packet)?;
                        }
                        control(&dev,12)?;
                        println!("{{\"frame\":true}}");
                        std::io::stdout().flush().map_err(|e|e.to_string())?;
                    }
                    Ok(())
                })();
                // The firmware also restores the saved effect after two seconds
                // without a frame, including a removed cable or killed helper.
                let stopped = (|| {
                    let _lock=crate::firmware::cli::board_lock()?;
                    let (_,dev,_)=crate::firmware::cli::the_keyboard()?;
                    control(&dev,13).map(|_|())
                })();
                result?;
                stopped?;
            }
            Some("identify") if args.len() == 1 => {
                let _lock = crate::firmware::cli::board_lock()?;
                let (location, dev, token) = crate::firmware::cli::the_keyboard()?;
                let (info, _) = crate::flash::read_info(&dev).map_err(|e| e.to_string())?;
                let editor = control(&dev, 1).ok();
                println!("{}", serde_json::json!({"location":location,"token":format!("0x{token:08x}"),
                    "protocol":"QMK","maxFrames":MAX_FRAMES,"jedec":info.jedec,
                    "editorSupported":editor.is_some(), "animationPlaying":editor.map(|r| r[9] != 0),
                    "renderTiming":editor.filter(|r| r[10] & 16 != 0).map(|r| serde_json::json!({
                        "frames": u32::from_le_bytes(r[24..28].try_into().unwrap()),
                        "lastFrameMs": u32::from_le_bytes(r[28..32].try_into().unwrap())
                    }))}));
            }
            Some("play") | Some("stop") if args.len() == 1 => {
                let _lock = crate::firmware::cli::board_lock()?;
                let (_, dev, _) = crate::firmware::cli::the_keyboard()?;
                control(&dev, if args[0] == "play" { 3 } else { 2 })?;
                println!("{}", serde_json::json!({"animationPlaying": args[0] == "play"}));
            }
            Some("settings") if args.len() == 1 => {
                let _lock = crate::firmware::cli::board_lock()?;
                let (_, dev, _) = crate::firmware::cli::the_keyboard()?;
                let caps = control(&dev, 1)?;
                let scene = read_scene(&dev)?;
                println!("{}", serde_json::json!({"scene":if validate_scene(&scene).is_ok() { Some(scene) } else { None },
                    "active":caps[16] != 0,"saved":caps[17] != 0,"brightness":caps[22],"speed":caps[23]}));
            }
            Some("download") if args.len()==2 || (args.len()==4 && args[2]=="--cancel") => {
                use std::io::Write;
                let _lock=crate::firmware::cli::board_lock()?;
                let (_,dev,_)=crate::firmware::cli::the_keyboard()?;
                let mut last=Instant::now()-Duration::from_secs(1);
                let data=download(&dev,|done,total| {
                    if args.get(3).is_some_and(|p|Path::new(p).exists()) { return Err("Animation read cancelled. The keyboard was unchanged.".into()); }
                    if last.elapsed()>=Duration::from_millis(100) || done==total {
                        println!("{}",serde_json::json!({"phase":"reading","done":done,"total":total}));
                        let _=std::io::stdout().flush();last=Instant::now();
                    }
                    Ok(())
                })?;
                let mut output=std::fs::OpenOptions::new().write(true).create_new(true).open(&args[1]).map_err(|e|e.to_string())?;
                output.write_all(&data).and_then(|_|output.sync_all()).map_err(|e|e.to_string())?;
            }
            Some("lighting") if args.len() == 2 => {
                let size = std::fs::metadata(&args[1]).map_err(|e| e.to_string())?.len();
                if size != SCENE_BYTES as u64 { return Err("Invalid lighting scene file size.".into()); }
                let bytes = std::fs::read(&args[1]).map_err(|e| e.to_string())?;
                validate_scene(&bytes)?;
                let _lock = crate::firmware::cli::board_lock()?;
                let (_, dev, _) = crate::firmware::cli::the_keyboard()?;
                let generation = save_scene(&dev, &bytes)?;
                println!("{}", serde_json::json!({"saved":true,"generation":generation}));
            }
            Some("upload") if args.len() == 2 || (args.len() == 4 && args[2] == "--cancel") => {
                let metadata = std::fs::metadata(&args[1]).map_err(|e| e.to_string())?;
                if metadata.len() > (HEADER_BYTES + MAX_FRAMES * FRAME_BYTES) as u64 {
                    return Err("The image exceeds the keyboard's animation slot.".into());
                }
                let bytes = std::fs::read(&args[1]).map_err(|e| e.to_string())?;
                validate_animation(&bytes)?;
                let _lock = crate::firmware::cli::board_lock()?;
                let (_, dev, _) = crate::firmware::cli::the_keyboard()?;
                control(&dev, 1)?;
                control(&dev, 2)?;
                let cancel = args.get(3).map(Path::new);
                let mut last = Instant::now() - Duration::from_secs(1);
                upload(&dev, &bytes, |phase, done, total| {
                    if phase != "done" && cancel.is_some_and(Path::exists) { return Err("Upload cancelled. Choose an image and upload again to replace the incomplete animation.".into()); }
                    if last.elapsed() >= Duration::from_millis(100) || phase == "done" {
                        use std::io::Write;
                        println!("{}", serde_json::json!({"phase":phase,"done":done,"total":total}));
                        let _ = std::io::stdout().flush();
                        last = Instant::now();
                    }
                    Ok(())
                })?;
                if let Err(warning) = control(&dev, 3) {
                    println!("{}", serde_json::json!({"phase":"done","done":bytes.len(),"total":bytes.len(),"warning":warning}));
                }
            }
            _ => return Err(USAGE.into()),
        }
        Ok(())
    })();
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => { eprintln!("{error}"); std::process::ExitCode::FAILURE },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use crate::hid::exchange::Sent;

    struct Flash {
        memory: RefCell<Vec<u8>>, reply: RefCell<Option<Vec<u8>>>, at: Cell<usize>,
        unlocked: Cell<bool>, corrupt_crc: bool, first_busy: Cell<bool>,
    }
    impl Flash {
        fn new(corrupt_crc: bool) -> Self {
            Self { memory: RefCell::new(vec![0x23; SECTOR * 9]), reply: RefCell::new(None),
                at: Cell::new(0), unlocked: Cell::new(false), corrupt_crc, first_busy: Cell::new(true) }
        }
    }
    impl Wire for Flash {
        fn write_report(&self, packet: &[u8], _: Duration) -> Result<Sent, crate::hid::Error> {
            let request = &packet[1..];
            let mut reply = packet.to_vec();
            reply[4] = 0;
            let decode = |bytes: &[u8]| u32::from_be_bytes([0,bytes[0],bytes[1],bytes[2]]);
            if self.first_busy.replace(false) { reply[4] = 1; }
            else { match request[2] {
                8 => self.unlocked.set(request[3] != 0),
                2 => {
                    assert!(self.unlocked.get());
                    let at = (decode(&request[3..6]) - ANIMATION_BASE) as usize;
                    self.memory.borrow_mut()[at..at + SECTOR].fill(0xff);
                }
                3 => self.at.set((decode(&request[3..6]) - ANIMATION_BASE) as usize),
                4 => {
                    let n = request[3] as usize;
                    let at = self.at.get();
                    self.memory.borrow_mut()[at..at+n].copy_from_slice(&request[4..4+n]);
                    self.at.set(at+n);
                }
                5 => {},
                6 => {
                    let at = (decode(&request[3..6]) - ANIMATION_BASE) as usize;
                    let n = decode(&request[6..9]) as usize;
                    let crc = crc32(&self.memory.borrow()[at..at+n]) ^ u32::from(self.corrupt_crc);
                    reply[5..9].copy_from_slice(&crc.to_be_bytes());
                }
                other => panic!("unexpected command {other}"),
            }}
            self.reply.replace(Some(reply));
            Ok(Sent::Yes)
        }
        fn read_report(&self, _: Duration) -> Result<Option<Vec<u8>>, crate::hid::Error> { Ok(self.reply.take()) }
    }
    fn blob() -> Vec<u8> {
        let mut bytes = vec![0xa5; HEADER_BYTES + FRAME_BYTES];
        bytes[0] = 1;
        bytes
    }
    #[test]
    fn a_verified_animation_is_published_and_the_unlock_is_cleared() {
        let board = Flash::new(false);
        let bytes = blob();
        upload(&board, &bytes, |_,_,_| Ok(())).unwrap();
        assert_eq!(&board.memory.borrow()[..bytes.len()], bytes);
        assert!(!board.unlocked.get());
    }
    #[test]
    fn payload_corruption_never_publishes_a_playable_header_and_relocks() {
        let board = Flash::new(true);
        assert!(upload(&board, &blob(), |_,_,_| Ok(())).is_err());
        assert_eq!(board.memory.borrow()[0], 0xff);
        assert!(!board.unlocked.get());
    }
    #[test]
    fn cancellation_keeps_the_header_empty_and_relocks() {
        let board = Flash::new(false);
        assert!(upload(&board, &blob(), |phase,done,_| {
            if phase == "uploading" && done > 100 { Err("cancel".into()) } else { Ok(()) }
        }).is_err());
        assert_eq!(board.memory.borrow()[0], 0xff);
        assert!(!board.unlocked.get());
    }
    #[test]
    fn malformed_and_overlapping_animations_are_rejected() {
        assert!(validate_animation(&[]).is_err());
        let mut blob = vec![0; HEADER_BYTES + FRAME_BYTES];
        assert!(validate_animation(&blob).is_err());
        blob[0] = 1;
        assert_eq!(validate_animation(&blob), Ok(1));
        blob.pop();
        assert!(validate_animation(&blob).is_err());
        blob[0] = 244;
        assert!(validate_animation(&blob).is_err());
        assert!(ANIMATION_BASE + (HEADER_BYTES + MAX_FRAMES * FRAME_BYTES) as u32 <= 0xce0000);
    }
    #[test]
    fn crc_matches_the_flash_protocols_ieee_check_value() {
        assert_eq!(crc32(b"123456789"), 0xcbf43926);
    }
    #[test]
    fn corrupt_prepared_image_is_rejected_before_upload() {
        let mut bytes=blob();bytes[244..248].copy_from_slice(b"STGI");
        let body=crc32(&bytes[256..]);bytes[248..252].copy_from_slice(&body.to_le_bytes());
        let header=crc32(&bytes[..252]);bytes[252..256].copy_from_slice(&header.to_le_bytes());
        assert_eq!(validate_animation(&bytes),Ok(1));
        bytes[300]^=1;
        let board=Flash::new(false);
        assert!(upload(&board,&bytes,|_,_,_|Ok(())).is_err());
        assert!(board.first_busy.get(),"no command reached the keyboard");
    }
}
