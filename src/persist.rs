use ziral_editor::save;
use ziral_sim::sim::Sim;

/// The build a save or record belongs to.
pub const BUILD_TAG: &str = match option_env!("ZIRAL_BUILD_TAG") {
    Some(tag) => tag,
    None => env!("CARGO_PKG_VERSION"),
};

pub const SLOT: &str = "ziral-save";
pub const BENCH_SLOT: &str = "ziral-bench-save";

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(inline_js = r#"
export function stored_save(slot) {
    try { return localStorage.getItem(slot); } catch (_) { return null; }
}
export function store_save(slot, save) {
    try { localStorage.setItem(slot, save); return null; } catch (error) { return String(error); }
}
export function forget_save(slot) {
    try { localStorage.removeItem(slot); } catch (_) {}
}
export function download_save(save) {
    const url = URL.createObjectURL(new Blob([save], {type: "application/json"}));
    const link = document.createElement("a");
    link.href = url;
    link.download = "ziral.json";
    link.click();
    URL.revokeObjectURL(url);
}
export function choose_save() {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = "application/json,.json";
    input.onchange = () => {
        const file = input.files[0];
        if (file) file.text().then(save => globalThis.ziralImportedSave = save).catch(error => refuse_save(String(error)));
    };
    input.click();
}
export function imported_save() {
    const save = globalThis.ziralImportedSave;
    delete globalThis.ziralImportedSave;
    return save;
}
export function refuse_save(reason) {
    console.error(reason);
    alert(reason);
}
"#)]
extern "C" {
    fn stored_save(slot: &str) -> Option<String>;
    fn store_save(slot: &str, save: &str) -> Option<String>;
    fn forget_save(slot: &str);
    fn download_save(save: &str);
    fn choose_save();
    fn imported_save() -> Option<String>;
    fn refuse_save(reason: &str);
}

#[cfg(not(target_arch = "wasm32"))]
fn stored_save(_: &str) -> Option<String> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn store_save(_: &str, _: &str) -> Option<String> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn forget_save(_: &str) {}

#[cfg(not(target_arch = "wasm32"))]
fn download_save(_: &str) {}

#[cfg(not(target_arch = "wasm32"))]
fn choose_save() {}

#[cfg(not(target_arch = "wasm32"))]
fn imported_save() -> Option<String> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn refuse_save(_: &str) {}

/// The world saved in this browser, or `fallback` when there is none to load.
pub fn restore(fallback: Sim) -> Sim {
    forget_save(BENCH_SLOT);
    let Some(text) = stored_save(SLOT) else {
        return fallback;
    };
    save::decode(&text, BUILD_TAG).unwrap_or_else(|reason| {
        refuse_save(&reason.to_string());
        fallback
    })
}

pub fn store(sim: &Sim, slot: &str) -> Result<(), String> {
    store_save(slot, &save::encode(sim, BUILD_TAG)).map_or(Ok(()), Err)
}

pub fn refuse(reason: &str) {
    refuse_save(reason);
}

pub fn download(sim: &Sim) {
    download_save(&save::encode(sim, BUILD_TAG));
}

pub fn choose() {
    choose_save();
}

pub fn take() -> Option<String> {
    imported_save()
}
