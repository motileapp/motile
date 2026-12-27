//! The Android app's way into the core: the JNI functions of `app.motile.core.Native`, around
//! the C functions of `motile_core::ffi`. Events wait in a queue that the app's event thread
//! takes them from, one `next` at a time, so that no thread of the core calls into Java.

use std::borrow::Cow;
use std::collections::HashSet;
use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::mpsc::{Receiver, Sender, SyncSender, TrySendError, channel, sync_channel};
use std::sync::{Mutex, OnceLock};

use jni::EnvUnowned;
use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{JByteArray, JClass, JObject, JString};

struct Queue {
    sender: Sender<String>,
    receiver: Mutex<Receiver<String>>,
}

static EVENTS: OnceLock<Queue> = OnceLock::new();

fn events() -> &'static Queue {
    EVENTS.get_or_init(|| {
        let (sender, receiver) = channel();
        Queue { sender, receiver: Mutex::new(receiver) }
    })
}

extern "C" fn received(json: *const c_char, thread_id: *const c_char, answers: u64, _context: *mut c_void) {
    if json.is_null() {
        return;
    }
    let json = unsafe { CStr::from_ptr(json) }.to_string_lossy();
    let thread_id = match thread_id.is_null() {
        true => Cow::Borrowed(""),
        false => unsafe { CStr::from_ptr(thread_id) }.to_string_lossy(),
    };
    let _ = events().sender.send(format!("{thread_id}\n{answers}\n{json}"));
}

/// Writes a line to the client's log.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_motile_core_Native_log<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    line: JString<'caller>,
) {
    env.with_env(|_env| -> Result<(), jni::errors::Error> {
        let Ok(line) = CString::new(line.to_string()) else { return Ok(()) };
        motile_core::ffi::motile_log(line.as_ptr());
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// Starts the core with an `api::Config` as JSON. `context` is the application's, which the
/// system's certificate checks need.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_motile_core_Native_start<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    context: JObject<'caller>,
    config: JString<'caller>,
) -> bool {
    env.with_env(|_env| -> Result<bool, jni::errors::Error> {
        #[cfg(target_os = "android")]
        {
            logcat::forward_stderr();
            give_context(_env, &context)?;
            rustls_platform_verifier::android::init_with_env(_env, context)?;
        }
        #[cfg(not(target_os = "android"))]
        let _ = context;
        let Ok(config) = CString::new(config.to_string()) else { return Ok(false) };
        events();
        Ok(motile_core::ffi::motile_start(config.as_ptr(), received, std::ptr::null_mut()))
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// Sends one command, an `api::Envelope` as JSON.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_motile_core_Native_send<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    command: JString<'caller>,
) {
    env.with_env(|_env| -> Result<(), jni::errors::Error> {
        let Ok(command) = CString::new(command.to_string()) else { return Ok(()) };
        motile_core::ffi::motile_send(command.as_ptr());
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// Waits for the next event and answers with the thread it belongs to and the command it answers,
/// each on a line of its own, and then the event as JSON.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_motile_core_Native_next<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
) -> JString<'caller> {
    env.with_env(|env| -> Result<JString<'caller>, jni::errors::Error> {
        let event = events().receiver.lock().ok().and_then(|receiver| receiver.recv().ok()).unwrap_or_default();
        JString::from_str(env, event)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// Frames of watched screens wait here for the app's screen thread, which takes them one
/// `screenNext` at a time. When it falls behind, frames are dropped until a keyframe, which is
/// asked for at once.
struct Frames {
    sender: SyncSender<Vec<u8>>,
    receiver: Mutex<Receiver<Vec<u8>>>,
    /// The servers a frame was dropped of, until their next keyframe.
    gapped: Mutex<HashSet<String>>,
}

static FRAMES: OnceLock<Frames> = OnceLock::new();
const FRAMES_WAITING: usize = 30;

fn frames() -> &'static Frames {
    FRAMES.get_or_init(|| {
        let (sender, receiver) = sync_channel(FRAMES_WAITING);
        Frames { sender, receiver: Mutex::new(receiver), gapped: Mutex::default() }
    })
}

/// A frame as `screenNext` answers: whether it is a keyframe (one byte), its time in microseconds
/// (eight, big-endian), the server id's length (two, big-endian), the id, then the H.264 access unit.
fn packed(server_id: &str, data: &[u8], timestamp_us: u64, keyframe: bool) -> Vec<u8> {
    let mut packed = Vec::with_capacity(11 + server_id.len() + data.len());
    packed.push(u8::from(keyframe));
    packed.extend(timestamp_us.to_be_bytes());
    packed.extend((server_id.len() as u16).to_be_bytes());
    packed.extend(server_id.as_bytes());
    packed.extend(data);
    packed
}

extern "C" fn screen_frame(
    server_id: *const c_char,
    data: *const u8,
    length: usize,
    timestamp_us: u64,
    keyframe: bool,
    _context: *mut c_void,
) {
    if server_id.is_null() || data.is_null() {
        return;
    }
    let server_id = unsafe { CStr::from_ptr(server_id) }.to_string_lossy();
    let data = unsafe { std::slice::from_raw_parts(data, length) };
    let mut gapped = frames().gapped.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    // After a dropped frame the next ones can't be decoded: they wait for the keyframe asked for.
    if !keyframe && gapped.contains(&*server_id) {
        return;
    }
    match frames().sender.try_send(packed(&server_id, data, timestamp_us, keyframe)) {
        Ok(()) if keyframe => {
            gapped.remove(&*server_id);
        }
        Ok(()) | Err(TrySendError::Disconnected(_)) => {}
        Err(TrySendError::Full(_)) => {
            // A dropped keyframe was the one asked for: another is needed.
            if gapped.insert(server_id.to_string()) || keyframe {
                ask_keyframe(&server_id);
            }
        }
    }
}

fn ask_keyframe(screen_id: &str) {
    let (server_id, bot_id) = match screen_id.split_once('/') {
        Some((server_id, bot_id)) => (server_id, Some(bot_id)),
        None => (screen_id, None),
    };
    let command = serde_json::json!({
        // The app numbers its commands from 1, so no answer waits for this one.
        "id": 0,
        "type": "screen_input",
        "server_id": server_id,
        "bot_id": bot_id,
        "input": { "type": "keyframe" },
    });
    let Ok(command) = CString::new(command.to_string()) else { return };
    motile_core::ffi::motile_send(command.as_ptr());
}

/// Sends the frames of watched screens to `screenNext` from now on.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_motile_core_Native_screenStart<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
) {
    env.with_env(|_env| -> Result<(), jni::errors::Error> {
        frames();
        motile_core::ffi::motile_screen_frames(screen_frame, std::ptr::null_mut());
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// Waits for the next frame of a watched screen, packed as `packed` says.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_motile_core_Native_screenNext<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
) -> JByteArray<'caller> {
    env.with_env(|env| -> Result<JByteArray<'caller>, jni::errors::Error> {
        let frame = frames().receiver.lock().ok().and_then(|receiver| receiver.recv().ok()).unwrap_or_default();
        env.byte_array_from_slice(&frame)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// Lays out a canvas component, a `canvas::Canvas` as JSON, and answers with its `canvas::Scene` as
/// JSON. Synchronous, on any thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_motile_core_Native_uiLayout<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    input: JString<'caller>,
) -> JString<'caller> {
    env.with_env(|env| -> Result<JString<'caller>, jni::errors::Error> {
        let scene = motile_core::render::openui::canvas::layout_json(&input.to_string());
        JString::from_str(env, scene)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// Answers the map's camera maths (`map::map_json`), JSON in and out. Synchronous, on any thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_motile_core_Native_uiMap<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    input: JString<'caller>,
) -> JString<'caller> {
    env.with_env(|env| -> Result<JString<'caller>, jni::errors::Error> {
        let answer = motile_core::render::openui::map::map_json(&input.to_string());
        JString::from_str(env, answer)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// Builds the page an HtmlView or a YouTube shows, a `web::PageRequest` as JSON, and answers with
/// its `web::Page` as JSON. Synchronous, on any thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_motile_core_Native_uiPage<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    input: JString<'caller>,
) -> JString<'caller> {
    env.with_env(|env| -> Result<JString<'caller>, jni::errors::Error> {
        let page = motile_core::render::openui::web::page_json(&input.to_string());
        JString::from_str(env, page)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// Whether a message of `text` is shown cut, for the copy shown while it travels. Synchronous, on
/// any thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_motile_core_Native_collapses<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    text: JString<'caller>,
) -> bool {
    env.with_env(|_env| -> Result<bool, jni::errors::Error> {
        Ok(motile_core::render::rows::collapses(&text.to_string(), &[]))
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// Whether the composer has a menu for the word that ends `before_cursor`. Synchronous, on any
/// thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_motile_core_Native_opensMenu<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    before_cursor: JString<'caller>,
) -> bool {
    env.with_env(|_env| -> Result<bool, jni::errors::Error> {
        Ok(motile_core::skills::opens_menu(&before_cursor.to_string()))
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// Which models a model picker's search finds (`model_search::matching_json`), JSON in and out.
/// Synchronous, on any thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_motile_core_Native_modelSearch<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    input: JString<'caller>,
) -> JString<'caller> {
    env.with_env(|env| -> Result<JString<'caller>, jni::errors::Error> {
        JString::from_str(env, motile_core::model_search::matching_json(&input.to_string()))
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// What a snooze menu offers, what a written time may mean and when a snooze ends
/// (`snooze::snooze_json`), JSON in and out. Synchronous, on any thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_motile_core_Native_snooze<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    input: JString<'caller>,
) -> JString<'caller> {
    env.with_env(|env| -> Result<JString<'caller>, jni::errors::Error> {
        let answer = motile_core::snooze::snooze_json(&input.to_string());
        JString::from_str(env, answer)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// Marks up an image (`markup::markup_json`), JSON in and out. Synchronous, on any thread;
/// `flatten` reads and writes the image, so it is asked off the main thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_motile_core_Native_markup<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    input: JString<'caller>,
) -> JString<'caller> {
    env.with_env(|env| -> Result<JString<'caller>, jni::errors::Error> {
        let answer = motile_core::markup::markup_json(&input.to_string());
        JString::from_str(env, answer)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// Reads or rewrites a message's marks of its attached files (`attachment_marks::marks_json`), JSON
/// in and out. Synchronous, on any thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_motile_core_Native_attachmentMarks<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    input: JString<'caller>,
) -> JString<'caller> {
    env.with_env(|env| -> Result<JString<'caller>, jni::errors::Error> {
        let answer = motile_core::attachment_marks::marks_json(&input.to_string());
        JString::from_str(env, answer)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// Drives the links canvas (`server_map::server_map_json`), JSON in and a frame as JSON out.
/// Synchronous, on any thread, without waiting for the core.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_motile_core_Native_serverMap<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    input: JString<'caller>,
) -> JString<'caller> {
    env.with_env(|env| -> Result<JString<'caller>, jni::errors::Error> {
        let answer = motile_core::server_map::server_map_json(&input.to_string());
        JString::from_str(env, answer)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// Opens what was pushed to this device with its key in `data_dir`, without the core running, and
/// answers with it as JSON (`{"type": "alert", …}` or `{"type": "work", …}`), or empty if it can't.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_motile_core_Native_openPush<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    data_dir: JString<'caller>,
    sealed: JString<'caller>,
) -> JString<'caller> {
    env.with_env(|env| -> Result<JString<'caller>, jni::errors::Error> {
        let data_dir = std::path::PathBuf::from(data_dir.to_string());
        let opened = motile_core::alerts::open_push(&data_dir, &sealed.to_string())
            .and_then(|pushed| serde_json::to_string(&pushed).ok())
            .unwrap_or_default();
        JString::from_str(env, opened)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// The drawing of a bot's face of `shape` ("cloud"), as JSON, for a notification's picture. Any
/// thread, without the core running.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_motile_core_Native_botFace<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    shape: JString<'caller>,
) -> JString<'caller> {
    env.with_env(|env| -> Result<JString<'caller>, jni::errors::Error> {
        JString::from_str(env, motile_core::bots::face::drawing_json(&shape.to_string()))
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// Gives the JVM and the application to the crates that ask Android itself through `ndk_context`,
/// like iroh's DNS resolver, which reads the system's nameservers. The reference is kept for good.
#[cfg(target_os = "android")]
fn give_context(env: &mut jni::Env, context: &JObject) -> Result<(), jni::errors::Error> {
    static GIVEN: std::sync::Once = std::sync::Once::new();
    let mut result = Ok(());
    GIVEN.call_once(|| {
        result = (|| {
            let vm = env.get_java_vm()?.get_raw();
            let context = env.new_global_ref(context)?.into_raw();
            unsafe { ndk_context::initialize_android_context(vm.cast(), context.cast()) };
            Ok(())
        })();
    });
    result
}

/// The core logs to stderr, which Android throws away: this sends it to logcat instead.
#[cfg(target_os = "android")]
mod logcat {
    use std::ffi::{CString, c_char};
    use std::fs::File;
    use std::io::{BufRead, BufReader};
    use std::os::fd::FromRawFd;
    use std::sync::Once;

    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(priority: i32, tag: *const c_char, text: *const c_char) -> i32;
    }

    const INFO: i32 = 4;

    pub fn forward_stderr() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let mut fds = [0; 2];
            if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 || unsafe { libc::dup2(fds[1], libc::STDERR_FILENO) } < 0 {
                return;
            }
            let reader = BufReader::new(unsafe { File::from_raw_fd(fds[0]) });
            std::thread::spawn(move || {
                let tag = c"motile";
                for line in reader.lines().map_while(Result::ok) {
                    let Ok(text) = CString::new(line) else { continue };
                    unsafe { __android_log_write(INFO, tag.as_ptr(), text.as_ptr()) };
                }
            });
        });
    }
}
