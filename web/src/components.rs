//! Shared UI primitives (MD3 styled). Page-specific subcomponents should live
//! inside their own page files to keep parallel work conflict-free.

use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

use crate::icons::Icon;

/// Copy `text` to the system clipboard via the async Clipboard API.
pub async fn copy_to_clipboard(text: &str) -> Result<(), String> {
    let window = web_sys::window().ok_or("no window")?;
    let nav = window.navigator();
    let clipboard = js_sys::Reflect::get(&nav, &"clipboard".into()).map_err(|e| format!("{e:?}"))?;
    let write_fn = js_sys::Reflect::get(&clipboard, &"writeText".into())
        .map_err(|e| format!("{e:?}"))?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| "clipboard.writeText unavailable".to_string())?;
    let promise = write_fn
        .call1(&clipboard, &wasm_bindgen::JsValue::from_str(text))
        .map_err(|e| format!("{e:?}"))?;
    let promise: js_sys::Promise = promise
        .dyn_into()
        .map_err(|_| "writeText did not return Promise".to_string())?;
    JsFuture::from(promise).await.map_err(|e| format!("{e:?}"))?;
    Ok(())
}

#[component]
pub fn CopyButton(text: String, #[prop(default = "复制")] label: &'static str) -> impl IntoView {
    let copied = RwSignal::new(false);
    let on_click = move |_| {
        let t = text.clone();
        leptos::task::spawn_local(async move {
            if copy_to_clipboard(&t).await.is_ok() {
                copied.set(true);
                // Reset the label after a short delay.
                gloo_free_timeout_reset(copied);
            }
        });
    };
    view! {
        <button type="button" class="md-btn md-btn-text" on:click=on_click>
            {move || if copied.get() {
                view! { <Icon name="check" /> <span>"已复制"</span> }.into_any()
            } else {
                view! { <Icon name="content_copy" /> <span>{label}</span> }.into_any()
            }}
        </button>
    }
}

// Minimal timeout without adding a timer crate: uses js_sys::Promise via a simple
// non-resetting flag if set_timeout is unavailable. Uses web_sys set_timeout.
fn gloo_free_timeout_reset(copied: RwSignal<bool>) {
    let window = match web_sys::window() {
        Some(w) => w,
        None => return,
    };
    let closure = wasm_bindgen::closure::Closure::once_into_js(move || copied.set(false));
    let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
        closure.as_ref().unchecked_ref(),
        1800,
    );
}

#[component]
pub fn CodeBlock(
    #[prop(default = "")] title: &'static str,
    code: String,
) -> impl IntoView {
    view! {
        <div class="md-code-block">
            <div class="md-code-header">
                <span>{title}</span>
                <CopyButton text=code.clone() />
            </div>
            <pre><code>{code}</code></pre>
        </div>
    }
}

#[component]
pub fn ThemeToggle() -> impl IntoView {
    let dark = RwSignal::new(false);
    // Read initial state from document attribute or media query on first click-free render.
    let is_dark_now = || {
        web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.document_element())
            .and_then(|el| el.get_attribute("data-theme"))
            .map(|v| v == "dark")
            .unwrap_or(false)
    };
    let on_click = move |_| {
        let next_dark = !is_dark_now();
        dark.set(next_dark);
        if let Some(el) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.document_element())
        {
            let theme = if next_dark { "dark" } else { "light" };
            let _ = el.set_attribute("data-theme", theme);
        }
    };
    view! {
        <button
            type="button"
            class="md-btn-icon"
            title="切换明暗主题"
            aria-label="切换明暗主题"
            on:click=on_click
        >
            {move || {
                // Track click-triggered signal updates while reading DOM attribute.
                let _ = dark.get();
                if is_dark_now() { view! { <Icon name="light_mode" /> } } else { view! { <Icon name="dark_mode" /> } }
            }}
        </button>
    }
}
