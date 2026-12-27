// SPDX-License-Identifier: MIT
//! The page: the games in this browser, adding one, and playing one. In the game, F12 opens its
//! settings.

use std::cell::{Cell, RefCell};

use js_sys::{Array, Map, Uint8Array};
use wasm_bindgen::prelude::*;

use crate::js::{self, Result};
use crate::store::{self, Info};
use crate::worker::CODE_VERSION;

/// `import()` of a module; its default export.
#[wasm_bindgen(
    inline_js = "export function load(url) { return import(url).then((m) => m.default); }"
)]
extern "C" {
    fn load(url: &str) -> js_sys::Promise;
}

const FONTS: [&str; 9] = [
    "LiberationSans-Regular.ttf",
    "LiberationSans-Bold.ttf",
    "LiberationSans-Italic.ttf",
    "LiberationSerif-Regular.ttf",
    "LiberationSerif-Bold.ttf",
    "LiberationSerif-Italic.ttf",
    "LiberationMono-Regular.ttf",
    "LiberationMono-Bold.ttf",
    "LiberationMono-Italic.ttf",
];

thread_local! {
    static WORKER: RefCell<JsValue> = const { RefCell::new(JsValue::UNDEFINED) };
    /// Resolves or rejects the request the worker is doing.
    static PENDING: RefCell<Option<(js_sys::Function, js_sys::Function)>> = const { RefCell::new(None) };
    static GERMAN: Cell<bool> = const { Cell::new(false) };
}

fn tr(english: &'static str, deutsch: &'static str) -> &'static str {
    if GERMAN.get() { deutsch } else { english }
}

fn document() -> JsValue {
    js::global("document")
}

fn element(id: &str) -> JsValue {
    js::call(&document(), "getElementById", &[id.into()]).unwrap_or(JsValue::NULL)
}

fn show(id: &str, on: bool) {
    js::set(&element(id), "hidden", !on);
}

fn text(id: &str, value: &str) {
    js::set(&element(id), "textContent", value);
}

/// A new element with a text, appended to `parent`.
fn append(parent: &JsValue, tag: &str, value: &str) -> Result {
    let e = js::call(&document(), "createElement", &[tag.into()])?;
    js::set(&e, "textContent", value);
    js::call(parent, "appendChild", std::slice::from_ref(&e))?;
    Ok(e)
}

fn button(parent: &JsValue, label: &str, mut click: impl FnMut() + 'static) -> Result {
    let b = append(parent, "button", label)?;
    js::set(&b, "type", "button");
    js::listen(&b, "click", move |_| click());
    Ok(b)
}

fn failed(message: &str) {
    text("error", message);
    show("error", !message.is_empty());
}

fn status(message: &str, done: f64, total: f64) {
    show("working", !message.is_empty());
    text("status", message);
    let bar = element("progress");
    js::set(&bar, "max", total.max(1.0));
    js::set(&bar, "value", done);
}

fn from_worker(event: JsValue) {
    let data = js::get(&event, "data");
    let get = |k: &str| js::get(&data, k);
    match get("type").as_string().as_deref() {
        Some("progress") => {
            let stage = match get("stage").as_string().as_deref() {
                Some("identify") => tr("Reading the installer", "Installer wird gelesen"),
                Some("lift") => tr("Reading the programs", "Programme werden gelesen"),
                Some("compile") => tr("Compiling the game's code", "Spielcode wird übersetzt"),
                Some("package") => tr("Packing the download", "Download wird gepackt"),
                _ => tr("Unpacking the game", "Spiel wird entpackt"),
            };
            let n = |k: &str| get(k).as_f64().unwrap_or(0.0);
            status(stage, n("done"), n("total"));
        }
        Some(kind @ ("done" | "error")) => {
            status("", 0.0, 1.0);
            if let Some((resolve, reject)) = PENDING.take() {
                let f = if kind == "done" { resolve } else { reject };
                let _ = f.call1(&JsValue::NULL, &get("text"));
            }
        }
        _ => {}
    }
}

/// Have the worker do something; one request at a time.
async fn work(request: JsValue) -> Result {
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        PENDING.set(Some((resolve, reject)));
    });
    WORKER.with_borrow(|w| js::call(w, "postMessage", &[request]))?;
    js::wait(promise.into()).await
}

fn busy() -> bool {
    PENDING.with_borrow(Option::is_some)
}

fn add(file: JsValue) {
    if file.is_undefined() || file.is_null() || busy() {
        return;
    }
    wasm_bindgen_futures::spawn_local(async move {
        failed("");
        let request = js::object(&[("kind", "add".into()), ("file", file)]);
        if let Err(e) = work(request).await {
            failed(&js::message(&e));
        }
        if let Err(e) = games().await {
            failed(&js::message(&e));
        }
    });
}

/// The five games: id and the title below the series' name.
const GAMES: [(&str, &str); 5] = [
    ("cultures1", "Discovery of Vinland"),
    ("cultures2", "Cultures 2: The Gates of Asgard"),
    ("northland", "Northland"),
    ("eighthwonder", "8th Wonder of the World"),
    ("saga", "Die Saga"),
];

/// A variant's language: its ending ("gog-de").
fn language(variant: &str) -> &str {
    match variant.rsplit('-').next() {
        Some("en") => "English",
        Some("de") => "Deutsch",
        Some("es") => "Español",
        Some("fr") => "Français",
        Some("it") => "Italiano",
        Some("pl") => "Polski",
        _ => variant,
    }
}

fn start(info: Info) {
    wasm_bindgen_futures::spawn_local(async move {
        if let Err(e) = play(info).await {
            status("", 0.0, 1.0);
            failed(&js::message(&e));
        }
    });
}

fn remove(key: String) {
    let question = tr(
        "Remove this game from the browser? Saved games stay.",
        "Dieses Spiel aus dem Browser entfernen? Spielstände bleiben erhalten.",
    );
    let yes = js::call(&js_sys::global(), "confirm", &[question.into()]);
    if !busy() && yes.is_ok_and(|y| y.is_truthy()) {
        wasm_bindgen_futures::spawn_local(async move {
            let done = store::remove(&key).await;
            if let Err(e) = done.and(games().await) {
                failed(&js::message(&e));
            }
        });
    }
}

fn class(element: &JsValue, name: &str) {
    js::set(element, "className", name);
}

/// The programs on this site that a game can be packed with: system and file.
async fn templates() -> Vec<(&'static str, String)> {
    let Ok(listed) = fetch("platforms.json").await else {
        return Vec::new();
    };
    let Ok(listed) = js_sys::JSON::parse(&String::from_utf8_lossy(&listed)) else {
        return Vec::new();
    };
    SYSTEMS
        .into_iter()
        .filter(|(system, _)| crate::package::target(system).is_some())
        .filter_map(|(system, name)| Some((name, js::get(&listed, system).as_string()?)))
        .collect()
}

/// A row of buttons, one for each system, that download the stored games `keys` (separated by
/// commas) with the program.
fn download_row(parent: &JsValue, templates: &[(&str, String)], keys: &str) -> Result<()> {
    let row = append(parent, "div", "")?;
    class(&row, "downloads");
    for (name, file) in templates {
        let title = if file.ends_with(".ipa") {
            tr(
                "Download as an app, to install with AltStore or Sideloadly",
                "Als App herunterladen, zu installieren mit AltStore oder Sideloadly",
            )
        } else {
            tr(
                "Download with the program, ready to play",
                "Mit dem Programm herunterladen, spielfertig",
            )
        };
        let (keys, file) = (keys.to_string(), file.clone());
        let take = button(&row, &format!("⬇ {name}"), move || {
            download(keys.clone(), file.clone())
        })?;
        js::set(&take, "title", title);
    }
    Ok(())
}

/// Pack the stored games for a system and hand the file to the browser to save.
fn download(keys: String, file: String) {
    if busy() {
        return;
    }
    wasm_bindgen_futures::spawn_local(async move {
        failed("");
        let done = async {
            let system = file
                .strip_prefix("cultures-")
                .and_then(|f| f.split_once('.'))
                .map_or("", |f| f.0);
            let request = js::object(&[
                ("kind", "package".into()),
                ("keys", keys.as_str().into()),
                ("system", system.into()),
                ("template", format!("downloads/{file}").into()),
            ]);
            let name = work(request).await?.as_string().unwrap_or_default();
            let folder = store::downloads().await?;
            let blob = store::blob(&folder, &name).await?;
            let url = js::call(&js::global("URL"), "createObjectURL", &[blob])?;
            let link = js::call(&document(), "createElement", &["a".into()])?;
            js::set(&link, "href", url);
            js::set(&link, "download", name);
            js::call(&link, "click", &[])?;
            Ok::<(), JsValue>(())
        };
        if let Err(e) = done.await {
            status("", 0.0, 1.0);
            failed(&js::message(&e));
        }
    });
}

/// A card for each game: its icon, and to play or add it.
async fn games() -> Result<()> {
    let stored = store::list(&GAMES.map(|g| g.0)).await?;
    let templates = templates().await;
    let list = element("games");
    js::set(&list, "textContent", "");
    for (id, title) in GAMES {
        let mut installs: Vec<&Info> = stored.iter().filter(|g| g.id == id).collect();
        // The browser's language first, then English.
        let wanted = js::get(&js::global("navigator"), "language");
        let wanted: String = wanted
            .as_string()
            .unwrap_or_default()
            .chars()
            .take(2)
            .collect();
        installs.sort_by_key(|g| {
            let code = g.variant.rsplit('-').next().unwrap_or_default();
            (code != wanted, code != "en")
        });
        let card = append(&list, "li", "")?;
        if installs.is_empty() {
            class(&card, "missing");
        }
        let icon = append(&card, "img", "")?;
        js::set(&icon, "src", format!("{id}.svg"));
        js::set(&icon, "alt", "");
        append(&card, "strong", title)?;
        if installs.is_empty() {
            append(
                &card,
                "small",
                tr("Not added yet", "Noch nicht hinzugefügt"),
            )?;
            let pick = || {
                let _ = js::call(&element("file"), "click", &[]);
            };
            button(&card, tr("Add …", "Hinzufügen …"), pick)?;
        }
        // One row per language.
        for g in installs {
            let row = append(&card, "div", "")?;
            let info = g.clone();
            let label = format!("▶ {}", language(&g.variant));
            let play = button(&row, &label, move || start(info.clone()))?;
            class(&play, "play");
            let key = g.key.clone();
            let gone = button(&row, "✕", move || remove(key.clone()))?;
            class(&gone, "remove");
            js::set(&gone, "title", tr("Remove", "Entfernen"));
            // The same game to run without a browser.
            if !templates.is_empty() {
                download_row(&card, &templates, &g.key)?;
            }
        }
    }
    // Every game and language in one.
    let all = element("all");
    js::set(&all, "textContent", "");
    if stored.len() > 1 && !templates.is_empty() {
        append(
            &all,
            "small",
            tr("All games in one download", "Alle Spiele in einem Download"),
        )?;
        let keys: Vec<&str> = stored.iter().map(|g| g.key.as_str()).collect();
        download_row(&all, &templates, &keys.join(","))?;
    }
    Ok(())
}

/// The systems the program is built for (platforms.json's keys) and their names.
const SYSTEMS: [(&str, &str); 8] = [
    ("windows-x86_64", "Windows"),
    ("windows-arm64", "Windows (ARM64)"),
    ("linux-x86_64", "Linux"),
    ("linux-arm64", "Linux (ARM64)"),
    ("macos-arm64", "macOS (Apple)"),
    ("macos-x86_64", "macOS (Intel)"),
    ("android", "Android"),
    ("ios", "iPhone, iPad"),
];

/// The program to download, as far as this site has it (tools/build-web): a system whose build
/// failed is shown, but off.
async fn downloads() -> Result<()> {
    // A site built without the programs has no list.
    let Ok(listed) = fetch("platforms.json").await else {
        return Ok(());
    };
    let listed = String::from_utf8_lossy(&listed);
    let listed = js_sys::JSON::parse(&listed)?;
    let list = element("systems");
    // (The iPhone's program can add no games: it is offered with one in it only.)
    for (system, name) in SYSTEMS.into_iter().filter(|s| s.0 != "ios") {
        let item = append(&list, "li", "")?;
        let link = append(&item, "a", name)?;
        class(&link, "button");
        match js::get(&listed, system).as_string() {
            Some(file) => {
                js::set(&link, "href", format!("downloads/{file}"));
                js::set(&link, "download", file);
            }
            None => js::set(
                &link,
                "title",
                tr("Not available at the moment", "Zurzeit nicht verfügbar"),
            ),
        }
    }
    show("downloads", true);
    Ok(())
}

async fn fetch(url: &str) -> Result<Vec<u8>> {
    let response = js::ask(&js_sys::global(), "fetch", &[url.into()]).await?;
    if !js::get(&response, "ok").is_truthy() {
        return Err(format!("{url}: not on this site").into());
    }
    store::bytes(&response).await
}

/// The canvas as large as fits, keeping the frame's aspect.
fn layout() {
    let canvas = element("canvas");
    let n = |o: &JsValue, k: &str| js::get(o, k).as_f64().unwrap_or(0.0);
    let (w, h) = (n(&canvas, "width"), n(&canvas, "height"));
    // Not before SDL has sized the canvas: it adopts a size the page gave.
    if w <= 1.0 || h <= 1.0 {
        return;
    }
    let window = js_sys::global();
    let f = (n(&window, "innerWidth") / w).min(n(&window, "innerHeight") / h);
    let style = js::get(&canvas, "style");
    for (name, size) in [("width", w * f), ("height", h * f)] {
        let value = format!("{}px", size.floor());
        let old = js::call(&style, "getPropertyValue", &[name.into()]);
        if old.ok().and_then(|v| v.as_string()).as_deref() != Some(&value) {
            let args = [name.into(), value.into(), "important".into()];
            let _ = js::call(&style, "setProperty", &args);
        }
    }
}

/// What the game writes is kept in IndexedDB: save it.
fn save(module: &JsValue) {
    let fs = js::get(module, "FS");
    let done = js::callback(|e| {
        if e.is_truthy() {
            failed(&format!("not saved: {}", js::message(&e)));
        }
    });
    let _ = js::call(&fs, "syncfs", &[false.into(), done]);
}

/// The player's files and environment, before its `main`.
fn prepare(module: &JsValue, files: &Map, user: &str, fonts: &[(&str, Vec<u8>)]) -> Result<()> {
    let fs = js::get(module, "FS");
    for dir in ["/data", "/data/game", "/fonts", user] {
        js::call(&fs, "mkdir", &[dir.into()])?;
    }
    js::set(module, "rcGameFiles", files);
    let game_fs = js::get(module, "rcGameFS");
    js::call(
        &fs,
        "mount",
        &[game_fs, js::object(&[]), "/data/game".into()],
    )?;
    let idbfs = js::get(module, "IDBFS");
    js::call(&fs, "mount", &[idbfs, js::object(&[]), user.into()])?;
    js::call(module, "addRunDependency", &["user".into()])?;
    let loaded = module.clone();
    let done = js::callback(move |_| {
        let _ = js::call(&loaded, "removeRunDependency", &["user".into()]);
    });
    js::call(&fs, "syncfs", &[true.into(), done])?;
    for (name, data) in fonts {
        let path = format!("/fonts/{name}");
        let data = Uint8Array::from(data.as_slice());
        js::call(&fs, "writeFile", &[path.into(), data.into()])?;
    }
    js::set(&js::get(module, "ENV"), "RC_FONT_DIR", "/fonts");
    Ok(())
}

async fn play(mut info: Info) -> Result<()> {
    if busy() {
        return Ok(());
    }
    failed("");
    if info.code_version != CODE_VERSION {
        let request = js::object(&[("kind", "update".into()), ("key", info.key.as_str().into())]);
        work(request).await?;
        info = store::info(&store::games().await?, &info.key).await?;
    }
    status(tr("Starting", "Wird gestartet"), 0.0, 1.0);
    let top = store::dir(&store::games().await?, &info.key, false).await?;
    let game = store::dir(&top, "game", false).await?;
    let files = Map::new();
    for d in &info.dirs {
        files.set(&format!("{d}/").into(), &js::object(&[("size", 0.into())]));
    }
    for (path, size) in &info.files {
        let blob = store::blob(&game, path).await?;
        let entry = js::object(&[("size", (*size as f64).into()), ("file", blob)]);
        files.set(&path.as_str().into(), &entry);
    }
    let code = store::bytes(&store::blob(&top, "code.wasm").await?).await?;
    let code = Uint8Array::from(code.as_slice());
    let code = js::ask(&js::global("WebAssembly"), "compile", &[code.into()]).await?;
    let mut fonts = Vec::new();
    for f in FONTS {
        fonts.push((f, fetch(&format!("player/fonts/{f}")).await?));
    }

    let base = js::get(&document(), "baseURI");
    let url = js::new("URL", &["player/cultures.js".into(), base])?;
    let url: String = js::get(&url, "href").as_string().unwrap_or_default();
    let create = js::wait(load(&url).into()).await?;

    let user = format!("/user-{}", info.id);
    let canvas = element("canvas");
    let prepared = user.clone();
    let pre_run = js::callback(move |module| {
        if let Err(e) = prepare(&module, &files, &prepared, &fonts) {
            failed(&js::message(&e));
        }
    });
    let log = |method: &str| {
        let console = js::global("console");
        let f: js_sys::Function = js::get(&console, method).into();
        f.bind0(&console)
    };
    // The module the callbacks work on, once it exists.
    let module_cell = js::object(&[]);
    let saved = module_cell.clone();
    let rc_save = js::callback(move |_| save(&js::get(&saved, "module")));
    let rc_failed = js::callback(|e| {
        show("menu", true);
        failed(&js::message(&e));
    });
    let options = js::object(&[
        ("canvas", canvas.clone()),
        ("print", log("log").into()),
        ("printErr", log("warn").into()),
        ("rcSave", rc_save),
        ("rcFailed", rc_failed),
        ("preRun", Array::of1(&pre_run).into()),
    ]);
    let create: js_sys::Function = create.into();
    let module = js::wait(create.call1(&JsValue::NULL, &options)?).await?;
    js::set(&module_cell, "module", module.clone());
    js::ask(&module, "rcLoadCode", &[code]).await?;

    status("", 0.0, 1.0);
    show("menu", false);
    show("player", true);
    js::call(&canvas, "focus", &[])?;
    let observer = js::new("MutationObserver", &[js::callback(|_| layout())])?;
    let watch = js::object(&[("attributes", true.into())]);
    js::call(&observer, "observe", &[canvas, watch])?;
    let window: JsValue = js_sys::global().into();
    js::listen(&window, "resize", |_| layout());
    let leaving = module.clone();
    js::listen(&window, "pagehide", move |_| save(&leaving));
    let hidden = module.clone();
    js::listen(&document(), "visibilitychange", move |_| {
        if js::get(&document(), "visibilityState")
            .as_string()
            .as_deref()
            == Some("hidden")
        {
            save(&hidden);
        }
    });

    let args = ["--game-dir", "/data/game", "--user-dir", &user];
    let args: Array = args.iter().map(|a| JsValue::from_str(a)).collect();
    let run = js::ask(&module, "callMain", &[args.into()]).await;
    if let Err(e) = run {
        // `exit` ends the program by throwing.
        if js::get(&e, "name").as_string().as_deref() != Some("ExitStatus") {
            failed(&js::message(&e));
        }
    }
    save(&module);
    show("menu", true);
    show("player", false);
    show("ended", true);
    show("library", false);
    Ok(())
}

fn setup() -> Result<()> {
    let language = js::get(&js::global("navigator"), "language");
    GERMAN.set(language.as_string().is_some_and(|l| l.starts_with("de")));
    for (id, english, deutsch) in [
        (
            "intro",
            "The Cultures games in your browser, from your own copy. Nothing is uploaded.",
            "Die Cultures-Spiele im Browser, aus deiner eigenen Kopie. Nichts wird hochgeladen.",
        ),
        (
            "add-hint",
            "The GOG installer of a game you own, the Cultures Gold CD image, or the zip of an installed Saga. Or drop it here.",
            "Der GOG-Installer eines eigenen Spiels, das CD-Abbild von Cultures Gold oder das Zip einer installierten Saga. Oder einfach hierher ziehen.",
        ),
        (
            "add-label",
            "Add installer, CD image or zip …",
            "Installer, CD-Abbild oder Zip hinzufügen …",
        ),
        (
            "ended-text",
            "The game has ended.",
            "Das Spiel wurde beendet.",
        ),
        ("again", "Back to the games", "Zurück zu den Spielen"),
        ("downloads-title", "Or as a program", "Oder als Programm"),
        (
            "downloads-hint",
            "Nothing of the games is in it: add your own copy in the program.",
            "Es enthält nichts von den Spielen: Füge deine eigene Kopie im Programm hinzu.",
        ),
        (
            "footer",
            "An unofficial fan project, not affiliated with or endorsed by the rights holders.",
            "Ein inoffizielles Fanprojekt, ohne Verbindung zu den Rechteinhabern oder deren Billigung.",
        ),
        (
            "keys",
            "F12 opens the settings.",
            "F12 öffnet die Einstellungen.",
        ),
    ] {
        text(id, tr(english, deutsch));
    }
    let input = element("file");
    let chosen = input.clone();
    js::listen(&input, "change", move |_| {
        let files = js::get(&chosen, "files");
        add(js::get(&files, "0"));
        js::set(&chosen, "value", "");
    });
    let body = js::get(&document(), "body");
    js::listen(&body, "dragover", |e| {
        let _ = js::call(&e, "preventDefault", &[]);
    });
    js::listen(&body, "drop", |e| {
        let _ = js::call(&e, "preventDefault", &[]);
        add(js::get(
            &js::get(&js::get(&e, "dataTransfer"), "files"),
            "0",
        ));
    });
    js::listen(&element("again"), "click", |_| {
        let _ = js::call(&js::global("location"), "reload", &[]);
    });
    Ok(())
}

pub async fn run() {
    if let Err(e) = setup() {
        failed(&js::message(&e));
        return;
    }
    // Also for a browser that cannot run the games.
    if let Err(e) = downloads().await {
        failed(&js::message(&e));
    }
    let wasm = js::global("WebAssembly");
    if js::get(&wasm, "Suspending").is_undefined() {
        failed(tr(
            "This browser cannot run the games: it needs WebAssembly stack switching (JSPI), which current versions of Chrome, Edge and Firefox have.",
            "Dieser Browser kann die Spiele nicht ausführen: Er braucht WebAssembly-Stack-Switching (JSPI), das aktuelle Versionen von Chrome, Edge und Firefox haben.",
        ));
        show("library", false);
        return;
    }
    let started = async {
        let options = js::object(&[("type", "module".into())]);
        let worker = js::new("Worker", &["boot.js".into(), options])?;
        js::set(&worker, "onmessage", js::callback(from_worker));
        WORKER.set(worker);
        games().await?;
        // Not awaited: Firefox asks the user, who may not answer.
        let storage = js::get(&js::global("navigator"), "storage");
        let _ = js::call(&storage, "persist", &[]);
        Ok::<(), JsValue>(())
    };
    if let Err(e) = started.await {
        failed(&js::message(&e));
    }
}
