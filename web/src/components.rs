//! Shared UI primitives (MD3 styled). Page-specific subcomponents should live
//! inside their own page files to keep parallel work conflict-free.

use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

use crate::api::{FREE_FILTERS, FreeFilter, ProviderMeta, free_tier_info, keyless_info};
use crate::icons::{Icon, IconSized};

/// Copy `text` to the system clipboard via the async Clipboard API.
pub async fn copy_to_clipboard(text: &str) -> Result<(), String> {
    let window = web_sys::window().ok_or("no window")?;
    let nav = window.navigator();
    let clipboard =
        js_sys::Reflect::get(&nav, &"clipboard".into()).map_err(|e| format!("{e:?}"))?;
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
    JsFuture::from(promise)
        .await
        .map_err(|e| format!("{e:?}"))?;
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
pub(crate) fn gloo_free_timeout_reset(copied: RwSignal<bool>) {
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
pub fn CodeBlock(#[prop(default = "")] title: &'static str, code: String) -> impl IntoView {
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

/// Full-size badges shown on cards / banners: green for keyless, blue for free tier.
#[component]
pub fn ProviderAccessBadges(meta: ProviderMeta) -> impl IntoView {
    let keyless = keyless_info(&meta);
    let free = free_tier_info(&meta);
    if keyless.is_none() && free.is_none() {
        return view! { <span></span> }.into_any();
    }
    view! {
        <span class="provider-access-badges">
            {keyless.map(|k| view! {
                <span class="md-badge md-badge-keyless" title=k.note>
                    <IconSized name="lock_open" size=13 />
                    {k.label}
                </span>
            })}
            {free.map(|f| view! {
                <span class="md-badge md-badge-free" title=f.note>
                    <IconSized name="card_giftcard" size=13 />
                    {f.label}
                </span>
            })}
        </span>
    }
    .into_any()
}

/// Compact tags embedded inside provider chips (at most two tiny labels).
#[component]
pub fn ProviderChipTags(meta: ProviderMeta) -> impl IntoView {
    let keyless = keyless_info(&meta);
    let free = free_tier_info(&meta);
    view! {
        {keyless.map(|k| view! {
            <span class="chip-tag chip-tag-keyless">{k.short_label}</span>
        })}
        {free.map(|f| {
            // When a chip already carries the keyless tag, only show the extra
            // free-tier tag for recurring monthly allowances to avoid clutter.
            let show = keyless.is_none() || f.short_label == "免费套餐";
            show.then(|| view! { <span class="chip-tag chip-tag-free">{f.short_label}</span> })
        })}
    }
}

/// Hint lines explaining keyless limits and free-tier caveats for `meta`.
#[component]
pub fn ProviderAccessNotes(meta: ProviderMeta) -> impl IntoView {
    let keyless = keyless_info(&meta);
    let free = free_tier_info(&meta);
    view! {
        {keyless.map(|k| view! { <div class="provider-access-note">{k.note}</div> })}
        {free.map(|f| view! { <div class="provider-access-note">{f.note}</div> })}
    }
}

/// Three-way filter chip group (`全部` / `免 Key 可用` / `有免费额度`).
#[component]
pub fn FreeFilterBar(
    filter: RwSignal<FreeFilter>,
    #[prop(default = false)] compact: bool,
) -> impl IntoView {
    let group_cls = if compact {
        "md-row free-filter-bar free-filter-bar-compact"
    } else {
        "md-row free-filter-bar"
    };
    view! {
        <div class=group_cls role="group" aria-label="按免费或免 Key 筛选供应商">
            {FREE_FILTERS.iter().copied().map(|f| {
                let cls_f = f;
                let key = match f {
                    FreeFilter::All => "all",
                    FreeFilter::Keyless => "keyless",
                    FreeFilter::FreeAllowance => "free",
                };
                view! {
                    <button
                        type="button"
                        data-free-filter=key
                        class=move || if filter.get() == cls_f { "md-chip md-chip-active" } else { "md-chip" }
                        aria-pressed=move || (filter.get() == cls_f).to_string()
                        on:click=move |_| filter.set(f)
                    >
                        {f.label()}
                    </button>
                }
            }).collect_view()}
        </div>
    }
}

#[component]
pub fn ThemeToggle() -> impl IntoView {
    const STORAGE_KEY: &str = "wsm-theme";

    let system_dark = || -> bool {
        let Some(w) = web_sys::window() else {
            return false;
        };
        let Ok(mql_fn) = js_sys::Reflect::get(&w, &"matchMedia".into()) else {
            return false;
        };
        let Ok(mql_fn) = mql_fn.dyn_into::<js_sys::Function>() else {
            return false;
        };
        let Ok(mql) = mql_fn.call1(&w, &"(prefers-color-scheme: dark)".into()) else {
            return false;
        };
        js_sys::Reflect::get(&mql, &"matches".into())
            .ok()
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    };

    let is_dark_now = move || match web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
        .and_then(|el| el.get_attribute("data-theme"))
        .as_deref()
    {
        Some("dark") => true,
        Some("light") => false,
        _ => system_dark(),
    };

    // Restore persisted theme before first render so the icon matches the page.
    if let Some(saved) = web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item(STORAGE_KEY).ok().flatten())
        .filter(|v| v == "light" || v == "dark")
        && let Some(el) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.document_element())
    {
        let _ = el.set_attribute("data-theme", &saved);
    }

    let dark = RwSignal::new(is_dark_now());
    let on_click = move |_| {
        let next_dark = !is_dark_now();
        let theme = if next_dark { "dark" } else { "light" };
        if let Some(el) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.document_element())
        {
            let _ = el.set_attribute("data-theme", theme);
        }
        if let Some(s) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
            let _ = s.set_item(STORAGE_KEY, theme);
        }
        dark.set(next_dark);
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
