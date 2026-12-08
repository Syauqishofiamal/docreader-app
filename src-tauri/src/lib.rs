//! DocReader's Tauri shell: a thin layer over doc-core.
//!
//! The page never sees a file path or gets file-system permissions. Picking a
//! file, opening it and parsing it all happen here in Rust; the page only
//! receives the parsed document (or a generic error) and, for PDFs and
//! pictures, the bytes. Files other apps send ("Open with", "Share") arrive
//! as an event here and take the same path as a picked file. Recent files are
//! kept here too; the page sees only ids and names.
//!
//! On Android a picked or shared file is first copied into the app's private
//! cache and read from there: some sources hand over a one-way stream, or
//! nothing a file can be opened from, and the readers need a real file.

#![forbid(unsafe_code)]

mod recent;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, MutexGuard};

use doc_core::{DocError, OpenResult};
use recent::{Entry, Location, Store};
use serde::Serialize;
use tauri::ipc::Response;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::FilePath;
use tauri_plugin_fs::{FsExt, OpenOptions};

/// How the current file reached the app; decides how Recent remembers it.
#[derive(Clone, Debug)]
enum Origin {
    /// The file picker (lasting access on Android).
    Picker,
    /// "Open with" or "Share" from another app (short-lived access).
    Incoming,
    /// Opened again from Recent.
    Recent(String),
}

#[derive(Clone)]
struct Chosen {
    path: FilePath,
    name: String,
    origin: Origin,
    /// The private copy it is read from (Android), once made.
    copy: Option<std::path::PathBuf>,
}

/// Files bigger than this are read straight from their source instead of copied.
#[cfg(target_os = "android")]
const MAX_COPY_BYTES: u64 = doc_core::limits::MAX_PDF_BYTES;

fn same_place(a: &FilePath, b: &FilePath) -> bool {
    match (a, b) {
        (FilePath::Path(x), FilePath::Path(y)) => x == y,
        (FilePath::Url(x), FilePath::Url(y)) => x == y,
        _ => false,
    }
}

/// The file being opened. Only Rust ever holds its address.
#[derive(Default)]
struct Picked(Mutex<Option<Chosen>>);

/// A file another app sent ("Open with", "Share"), until the page takes it.
#[derive(Default)]
struct Incoming(Mutex<Option<FilePath>>);

/// The recent list, one change at a time.
struct Recents {
    store: Store,
    busy: Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What the page receives on failure: a code and a plain, generic message.
#[derive(Debug, Serialize)]
struct UiError {
    code: &'static str,
    message: &'static str,
}

impl From<DocError> for UiError {
    fn from(e: DocError) -> Self {
        // Details go to the log only. DocError never contains document text.
        log::warn!("open failed: {e}");
        UiError { code: e.code(), message: e.user_message() }
    }
}

fn internal() -> UiError {
    UiError::from(DocError::Internal)
}

fn gone() -> UiError {
    UiError { code: "gone", message: "This file can't be opened from here any more. Open it again from where you got it." }
}

/// Backstop: a panic anywhere in a command becomes an error, not a crash.
fn guarded<T>(f: impl FnOnce() -> Result<T, DocError>) -> Result<T, UiError> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(result) => result.map_err(UiError::from),
        Err(_) => Err(internal()),
    }
}

/// Opens the chosen file. On Android a content:// address goes through the
/// system's content resolver (fs plugin); private copies and desktop files are
/// plain paths.
fn open_picked(app: &AppHandle, path: &FilePath) -> Result<std::fs::File, DocError> {
    match path {
        FilePath::Path(p) => Ok(std::fs::File::open(p)?),
        FilePath::Url(_) => {
            let mut opts = OpenOptions::new();
            opts.read(true);
            app.fs().open(path.clone(), opts).map_err(DocError::from)
        }
    }
}

/// Opens the chosen file: its private copy when there is one, else its source.
fn open_chosen(app: &AppHandle, chosen: &Chosen) -> Result<std::fs::File, DocError> {
    match &chosen.copy {
        Some(copy) => Ok(std::fs::File::open(copy)?),
        None => open_picked(app, &chosen.path),
    }
}

/// Makes the private copy of a content address (Android). A file over the copy
/// limit is read from its source; a source that refuses or has nothing is an
/// error here, before anything else tries it.
#[cfg(target_os = "android")]
fn with_copy(app: &AppHandle, mut chosen: Chosen) -> Result<Chosen, DocError> {
    use android_files::Copied;
    let FilePath::Url(url) = &chosen.path else { return Ok(chosen) };
    if chosen.copy.is_some() {
        return Ok(chosen);
    }
    match android_files::cache_copy(app, url.as_str(), MAX_COPY_BYTES) {
        Copied::Path(p) => chosen.copy = Some(p),
        Copied::TooLarge | Copied::Failed => {}
        Copied::NoAccess => return Err(DocError::Io(std::io::ErrorKind::PermissionDenied)),
    }
    Ok(chosen)
}

#[cfg(not(target_os = "android"))]
fn with_copy(_app: &AppHandle, chosen: Chosen) -> Result<Chosen, DocError> {
    Ok(chosen)
}

/// The app's own Android plugin (`src-tauri/android/DocReaderPlugin.kt`, copied
/// into the generated project by CI): the file picker with lasting access, a
/// file's real name (addresses look like `.../document/192486`), giving access
/// back, and the phone's font size for the page.
#[cfg(target_os = "android")]
mod android_files {
    use serde::{Deserialize, Serialize};
    use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
    use tauri::{AppHandle, Manager, Runtime};

    pub struct DocPlugin<R: Runtime>(PluginHandle<R>);

    #[derive(Serialize)]
    struct Args<'a> {
        uri: &'a str,
    }

    #[derive(Deserialize)]
    struct NameReply {
        name: Option<String>,
    }

    #[derive(Deserialize)]
    struct PickReply {
        uri: Option<String>,
    }

    pub fn init<R: Runtime>() -> TauriPlugin<R> {
        Builder::new("docreader")
            .setup(|app, api| {
                let handle = api.register_android_plugin("com.syauqi.docreader", "DocReaderPlugin")?;
                app.manage(DocPlugin(handle));
                Ok(())
            })
            .build()
    }

    /// Blocking (waits for the user): call it off the main thread.
    pub fn pick<R: Runtime>(app: &AppHandle<R>) -> Option<String> {
        let state = app.try_state::<DocPlugin<R>>()?;
        let reply: PickReply = state.0.run_mobile_plugin("pickFile", ()).ok()?;
        reply.uri
    }

    /// Blocking: call it off the main thread.
    pub fn lookup<R: Runtime>(app: &AppHandle<R>, uri: &str) -> Option<String> {
        let state = app.try_state::<DocPlugin<R>>()?;
        let reply: NameReply = state.0.run_mobile_plugin("displayName", Args { uri }).ok()?;
        reply.name.filter(|n| !n.trim().is_empty())
    }

    #[derive(Serialize)]
    struct FullscreenArgs {
        on: bool,
    }

    /// Hides or shows the phone's status and navigation bars. Blocking: call it off the main thread.
    pub fn fullscreen<R: Runtime>(app: &AppHandle<R>, on: bool) {
        if let Some(state) = app.try_state::<DocPlugin<R>>() {
            let done: Result<serde_json::Value, _> = state.0.run_mobile_plugin("setFullscreen", FullscreenArgs { on });
            if done.is_err() {
                log::warn!("could not change full screen");
            }
        }
    }

    #[derive(Serialize)]
    struct CopyArgs<'a> {
        uri: &'a str,
        max: u64,
    }

    #[derive(Deserialize)]
    struct CopyReply {
        path: Option<String>,
        error: Option<String>,
    }

    pub enum Copied {
        Path(std::path::PathBuf),
        TooLarge,
        /// The source refused or has no file: reading it directly would fail too.
        NoAccess,
        Failed,
    }

    /// Copies a content address into the app's private cache. Blocking: call it off the main thread.
    pub fn cache_copy<R: Runtime>(app: &AppHandle<R>, uri: &str, max: u64) -> Copied {
        let Some(state) = app.try_state::<DocPlugin<R>>() else { return Copied::Failed };
        match state.0.run_mobile_plugin::<CopyReply>("cacheCopy", CopyArgs { uri, max }) {
            Ok(CopyReply { path: Some(p), .. }) => Copied::Path(p.into()),
            Ok(CopyReply { error: Some(e), .. }) => match e.as_str() {
                "too_large" => Copied::TooLarge,
                "no_access" | "missing" => Copied::NoAccess,
                _ => Copied::Failed,
            },
            _ => Copied::Failed,
        }
    }

    /// Sizes of the status bar, navigation bar and notch, in CSS pixels.
    #[derive(Debug, Default, Deserialize, Serialize)]
    pub struct Insets {
        top: Option<f64>,
        right: Option<f64>,
        bottom: Option<f64>,
        left: Option<f64>,
    }

    pub fn insets<R: Runtime>(app: &AppHandle<R>) -> Insets {
        app.try_state::<DocPlugin<R>>()
            .and_then(|state| state.0.run_mobile_plugin::<Insets>("safeInsets", ()).ok())
            .unwrap_or_default()
    }

    /// Gives lasting access back once a file leaves Recent.
    pub fn release<R: Runtime>(app: &AppHandle<R>, uri: &str) {
        if let Some(state) = app.try_state::<DocPlugin<R>>() {
            let done: Result<serde_json::Value, _> = state.0.run_mobile_plugin("releaseUri", Args { uri });
            if done.is_err() {
                log::warn!("could not give back access to a recent file");
            }
        }
    }
}

/// The system file picker. On Android it asks for lasting read access, so the
/// file can be opened again from Recent. Blocking: call it off the main thread.
#[cfg(target_os = "android")]
fn pick_with_system(app: &AppHandle) -> Option<FilePath> {
    android_files::pick(app).and_then(|u| u.parse().ok()).map(FilePath::Url)
}

#[cfg(not(target_os = "android"))]
fn pick_with_system(app: &AppHandle) -> Option<FilePath> {
    use tauri_plugin_dialog::DialogExt;
    app.dialog().file().blocking_pick_file()
}

/// Gives back lasting access the recent list no longer needs.
fn give_back(app: &AppHandle, released: recent::Released) {
    #[cfg(target_os = "android")]
    {
        for uri in released.uris {
            android_files::release(app, &uri);
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = (app, released);
}

/// The picked file's real name where the system can tell us, else one from its address.
fn picked_name(app: &AppHandle, path: &FilePath) -> String {
    #[cfg(target_os = "android")]
    {
        if let FilePath::Url(u) = path
            && let Some(name) = android_files::lookup(app, u.as_str())
        {
            return name.chars().take(255).collect();
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = app;
    display_name(path)
}

/// A name to show and to use as a hint between kinds of text.
fn display_name(path: &FilePath) -> String {
    let raw = match path {
        FilePath::Path(p) => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        FilePath::Url(u) => {
            let decoded = percent_decode(u.path());
            decoded.rsplit(['/', ':']).next().unwrap_or_default().to_owned()
        }
    };
    // Some providers only give a number (".../document/192486"): that is not a name.
    let looks_like_id = !raw.contains('.') && raw.chars().all(|c| c.is_ascii_digit());
    if raw.trim().is_empty() || looks_like_id { "Document".to_owned() } else { raw }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b == b'%'
            && let Some(hex) = bytes.get(i + 1..i + 3)
            && let Ok(h) = u8::from_str_radix(&String::from_utf8_lossy(hex), 16)
        {
            out.push(h);
            i += 3;
            continue;
        }
        out.push(b);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Adds a file that opened well to Recent (or moves it to the top).
fn remember(app: &AppHandle, chosen: &Chosen, opened: &OpenResult) {
    let recents = app.state::<Recents>();
    let _busy = lock(&recents.busy);
    let store = &recents.store;
    let uri = match &chosen.path {
        FilePath::Url(u) => Some(u.to_string()),
        FilePath::Path(_) => None,
    };
    let source = uri.as_deref().map_or("Files", recent::source_of);
    let entry = |id: String, location: Location| Entry {
        id,
        name: chosen.name.clone(),
        format: opened.format.to_owned(),
        source: source.to_owned(),
        opened_at: recent::now(),
        size: opened.size,
        location,
    };
    let outcome = match &chosen.origin {
        Origin::Recent(id) => store.touch(id).map(|()| recent::Released::default()),
        Origin::Picker => {
            let location = match (&chosen.path, uri) {
                (_, Some(u)) => Location::Uri(u),
                (FilePath::Path(p), None) => Location::Path(p.to_string_lossy().into_owned()),
                _ => Location::Gone,
            };
            store.add(entry(recent::new_id(), location))
        }
        // Access from another app ends soon: keep a private copy if it is small.
        Origin::Incoming => {
            let id = recent::new_id();
            let copy = open_chosen(app, chosen).ok().and_then(|f| store.keep_copy(&id, f).ok().flatten());
            store.add(entry(id, copy.map_or(Location::Gone, Location::Copy)))
        }
    };
    match outcome {
        Ok(released) => give_back(app, released),
        Err(e) => log::warn!("recent files not saved: {e}"),
    }
}

/// A recent file whose access ended can't be opened from Recent any more.
fn access_ended(app: &AppHandle, id: &str) {
    let recents = app.state::<Recents>();
    let released = {
        let _busy = lock(&recents.busy);
        recents.store.mark_gone(id)
    };
    if let Ok(released) = released {
        give_back(app, released);
    }
}

/// Shows the system file picker. Returns the file's name, or nothing if cancelled.
#[tauri::command]
async fn pick_file(app: AppHandle, picked: State<'_, Picked>) -> Result<Option<String>, UiError> {
    let chosen = tauri::async_runtime::spawn_blocking(move || {
        let path = pick_with_system(&app)?;
        let name = picked_name(&app, &path);
        Some(Chosen { path, name, origin: Origin::Picker, copy: None })
    })
    .await
    .map_err(|_| internal())?;
    let Some(chosen) = chosen else { return Ok(None) };
    let name = chosen.name.clone();
    *lock(&picked.0) = Some(chosen);
    Ok(Some(name))
}

/// Parses the chosen file with doc-core, then remembers it in Recent.
#[tauri::command]
async fn open_picked_file(app: AppHandle, picked: State<'_, Picked>) -> Result<OpenResult, UiError> {
    let chosen = lock(&picked.0).clone().ok_or_else(internal)?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut chosen = chosen;
        let result = guarded(|| {
            chosen = with_copy(&app, chosen.clone())?;
            // Later reads (the PDF, pictures) use the same copy, unless another file was chosen meanwhile.
            let state = app.state::<Picked>();
            let mut current = lock(&state.0);
            if current.as_ref().is_some_and(|c| same_place(&c.path, &chosen.path)) {
                *current = Some(chosen.clone());
            }
            drop(current);
            let file = open_chosen(&app, &chosen)?;
            doc_core::open_file(file, &chosen.name)
        });
        let _ = catch_unwind(AssertUnwindSafe(|| match (&result, &chosen.origin) {
            (Ok(opened), _) => remember(&app, &chosen, opened),
            (Err(e), Origin::Recent(id)) if e.code == "io" => access_ended(&app, id),
            _ => {}
        }));
        result
    })
    .await
    .map_err(|_| internal())?
}

/// The chosen PDF's bytes for the viewer, after doc-core's size and type checks.
#[tauri::command]
async fn pdf_bytes(app: AppHandle, picked: State<'_, Picked>) -> Result<Response, UiError> {
    let chosen = lock(&picked.0).clone().ok_or_else(internal)?;
    let bytes = tauri::async_runtime::spawn_blocking(move || {
        guarded(|| {
            let file = open_chosen(&app, &chosen)?;
            doc_core::read_pdf(file)
        })
    })
    .await
    .map_err(|_| internal())??;
    Ok(Response::new(bytes))
}

/// The chosen picture's bytes for the viewer, after doc-core's size, type and picture-size checks.
#[tauri::command]
async fn image_bytes(app: AppHandle, picked: State<'_, Picked>) -> Result<Response, UiError> {
    let chosen = lock(&picked.0).clone().ok_or_else(internal)?;
    let bytes = tauri::async_runtime::spawn_blocking(move || {
        guarded(|| {
            let file = open_chosen(&app, &chosen)?;
            doc_core::read_image(file)
        })
    })
    .await
    .map_err(|_| internal())??;
    Ok(Response::new(bytes))
}

/// A picture stored inside the chosen document (a slide picture, a picture in
/// a Word file or e-book), by the name the document model gave it. doc-core
/// checks the file again and returns only real pictures within the limits.
#[tauri::command]
async fn part_picture(app: AppHandle, picked: State<'_, Picked>, name: String) -> Result<Response, UiError> {
    let chosen = lock(&picked.0).clone().ok_or_else(internal)?;
    let bytes = tauri::async_runtime::spawn_blocking(move || {
        guarded(|| {
            let file = open_chosen(&app, &chosen)?;
            doc_core::read_part_picture(file, &name)
        })
    })
    .await
    .map_err(|_| internal())??;
    Ok(Response::new(bytes))
}

/// Full screen for pictures and slides: on Android the status and navigation
/// bars hide (a swipe shows them for a moment). On a computer the page's own
/// bars hide and the window stays as it is.
#[tauri::command]
async fn set_fullscreen(app: AppHandle, on: bool) -> Result<(), UiError> {
    #[cfg(target_os = "android")]
    tauri::async_runtime::spawn_blocking(move || android_files::fullscreen(&app, on)).await.map_err(|_| internal())?;
    #[cfg(not(target_os = "android"))]
    let _ = (app, on);
    Ok(())
}

/// The phone's bar and notch sizes in CSS pixels, for WebView versions that
/// don't give them to the page (env(safe-area-inset-*) stays 0 there).
#[tauri::command]
async fn safe_insets(app: AppHandle) -> Result<serde_json::Value, UiError> {
    #[cfg(target_os = "android")]
    let insets = tauri::async_runtime::spawn_blocking(move || android_files::insets(&app)).await.map_err(|_| internal())?;
    #[cfg(target_os = "android")]
    let insets = serde_json::to_value(insets).map_err(|_| internal())?;
    #[cfg(not(target_os = "android"))]
    let insets = {
        let _ = app;
        serde_json::json!({})
    };
    Ok(insets)
}

/// A file another app sent, if one is waiting. It becomes the chosen file;
/// the page gets only its name, then opens it like a picked one.
#[tauri::command]
async fn take_opened_file(
    app: AppHandle,
    incoming: State<'_, Incoming>,
    picked: State<'_, Picked>,
) -> Result<Option<String>, UiError> {
    let Some(path) = lock(&incoming.0).take() else { return Ok(None) };
    let chosen = tauri::async_runtime::spawn_blocking(move || {
        let name = picked_name(&app, &path);
        Chosen { path, name, origin: Origin::Incoming, copy: None }
    })
    .await
    .map_err(|_| internal())?;
    let name = chosen.name.clone();
    *lock(&picked.0) = Some(chosen);
    Ok(Some(name))
}

/// The recent list, newest first.
#[tauri::command]
async fn recent_files(recents: State<'_, Recents>) -> Result<Vec<recent::Item>, UiError> {
    let _busy = lock(&recents.busy);
    Ok(recents.store.load().iter().map(recent::Item::from).collect())
}

/// Makes a recent file the chosen file. Returns its name.
#[tauri::command]
async fn open_recent(id: String, picked: State<'_, Picked>, recents: State<'_, Recents>) -> Result<String, UiError> {
    let entry = {
        let _busy = lock(&recents.busy);
        recents.store.get(&id)
    }
    .ok_or_else(gone)?;
    let path = match &entry.location {
        Location::Uri(u) => u.parse().ok().map(FilePath::Url),
        Location::Path(p) => Some(FilePath::Path(p.into())),
        Location::Copy(file) => recents.store.copy_path(file).map(FilePath::Path),
        Location::Gone => None,
    }
    .ok_or_else(gone)?;
    *lock(&picked.0) = Some(Chosen { path, name: entry.name.clone(), origin: Origin::Recent(entry.id), copy: None });
    Ok(entry.name)
}

/// Removes one file from Recent (and its private copy, if any).
#[tauri::command]
async fn remove_recent(app: AppHandle, id: String) -> Result<(), UiError> {
    tauri::async_runtime::spawn_blocking(move || {
        let recents = app.state::<Recents>();
        let released = {
            let _busy = lock(&recents.busy);
            recents.store.remove(&id)
        };
        released.map(|r| give_back(&app, r)).map_err(|e| {
            log::warn!("could not remove a recent file: {e}");
            internal()
        })
    })
    .await
    .map_err(|_| internal())?
}

/// Empties Recent and deletes every private copy, including the one being read.
#[tauri::command]
async fn clear_recent(app: AppHandle) -> Result<(), UiError> {
    tauri::async_runtime::spawn_blocking(move || {
        let copy = lock(&app.state::<Picked>().0).as_ref().and_then(|c| c.copy.clone());
        if let Some(copy) = copy
            && std::fs::remove_file(&copy).is_err()
        {
            log::warn!("could not delete the private copy");
        }
        let recents = app.state::<Recents>();
        let released = {
            let _busy = lock(&recents.busy);
            recents.store.clear()
        };
        released.map(|r| give_back(&app, r)).map_err(|e| {
            log::warn!("could not clear recent files: {e}");
            internal()
        })
    })
    .await
    .map_err(|_| internal())?
}

/// "Open with" and "Share" from other apps (WhatsApp, Files, Gmail...) arrive
/// here on Android, at start-up or while the app is open. The address stays in
/// Rust; the page is only told that a file is waiting.
fn on_event(app: &AppHandle, event: tauri::RunEvent) {
    #[cfg(target_os = "android")]
    {
        use tauri::Emitter;
        if let tauri::RunEvent::Opened { urls } = event
            // content:// addresses come with a read grant for that one file.
            && let Some(url) = urls.into_iter().find(|u| u.scheme() == "content")
        {
            *lock(&app.state::<Incoming>().0) = Some(FilePath::Url(url));
            if let Err(e) = app.emit("file-opened", ()) {
                log::warn!("could not tell the page about an opened file: {e}");
            }
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = (app, event);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(target_os = "android")]
    android_logger::init_once(
        android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("DocReader"),
    );

    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init());
    #[cfg(target_os = "android")]
    let builder = builder.plugin(android_files::init());
    let built = builder
        .manage(Picked::default())
        .manage(Incoming::default())
        .setup(|app| {
            // The recent list lives in the app's private data folder.
            let dir = app.path().app_data_dir()?;
            app.manage(Recents { store: Store::new(dir), busy: Mutex::new(()) });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            pick_file,
            open_picked_file,
            pdf_bytes,
            image_bytes,
            part_picture,
            set_fullscreen,
            safe_insets,
            take_opened_file,
            recent_files,
            open_recent,
            remove_recent,
            clear_recent
        ])
        .build(tauri::generate_context!());
    match built {
        Ok(app) => app.run(on_event),
        Err(e) => log::error!("DocReader failed to start: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_android_content_uris() {
        let url = "content://com.android.externalstorage.documents/document/primary%3ADownload%2Freport.xlsx";
        let p = FilePath::Url(url.parse().unwrap_or_else(|_| unreachable!()));
        assert_eq!(display_name(&p), "report.xlsx");
        let id_only = "content://com.android.providers.downloads.documents/document/192486";
        let p = FilePath::Url(id_only.parse().unwrap_or_else(|_| unreachable!()));
        assert_eq!(display_name(&p), "Document");
        assert_eq!(percent_decode("a%20b%zz"), "a b%zz");
    }

    #[test]
    fn errors_are_generic() {
        let e = UiError::from(DocError::Corrupt("zip"));
        assert_eq!(e.code, "corrupt");
        assert!(!e.message.contains("zip"));
    }
}
