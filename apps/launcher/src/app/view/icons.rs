use super::{Ui, svg, window};

pub(super) const PAUSE: &str = r#"<path stroke-width="3.5" d="M8 5v14M16 5v14"/>"#;
pub(super) const RESUME: &str = r#"<path d="M6 4v16l14-8Z"/>"#;

pub(super) const JOURNAL: &str = r#"<path d="M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2ZM7 9l3 3-3 3m6 0h4"/>"#;
pub(super) const COPY: &str = r#"<rect x="8" y="8" width="13" height="13" rx="2"/><path d="M16 5V4a1 1 0 0 0-1-1H5a2 2 0 0 0-2 2v10a1 1 0 0 0 1 1h1"/>"#;
pub(super) const LIBRARY: &str =
    r#"<path d="m12 3 10 5-10 5L2 8zM2 12l10 5 10-5M2 16l10 5 10-5"/>"#;
pub(super) const DOWNLOAD: &str =
    r##"<path stroke="#18181b" stroke-width="2.2" d="M12 3v12m-5-5 5 5 5-5M4 16v4h16v-4"/>"##;
pub(super) const TRASH: &str = r#"<path d="M3 6h18M9 6V3h6v3m-10 0 1 14h12l1-14m-9 4v6m4-6v6"/>"#;
pub(super) const MARK: &str = r##"<path fill="#ffce88" d="M12 0 23 6 12 12 1 6Z"/><path fill="#ff9752" d="M1 7 11.5 13v11L1 18Z"/><path fill="#e46139" d="M12.5 13 23 7v11l-10.5 6Z"/><path fill="#10141e" d="m4 10 5 2.8v5L7 16.7v-2l-1-.55v2L4 15Z"/>"##;
pub(super) const FOLDER: &str = r#"<path d="M3 6a2 2 0 0 1 2-2h5l2 3h7a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"/><path d="M3 10h18"/>"#;
pub(super) const SETTINGS: &str = r#"<path d="M4 7h3m5 0h8M4 17h8m5 0h3"/><circle cx="9.5" cy="7" r="2.5"/><circle cx="14.5" cy="17" r="2.5"/>"#;
pub(super) const MS: &str = r##"<path fill="#f35325" d="M1 1h10v10H1Z"/><path fill="#81bc06" d="M13 1h10v10H13Z"/><path fill="#05a6f0" d="M1 13h10v10H1Z"/><path fill="#ffba08" d="M13 13h10v10H13Z"/>"##;
pub(super) const PLAY: &str =
    r##"<path d="M5 4Q5 1 8 3L21 11Q23 12 21 13L8 21Q5 23 5 20Z" fill="#18181b"/>"##;
pub(super) const RELOAD: &str = r#"<path d="M20 5v6h-6m6 0a8 8 0 1 0-1.6 6"/>"#;
pub(super) const BACK: &str = r#"<path d="m11 5-7 7 7 7M4 12h16"/>"#;
pub(super) const MEMORY: &str = r#"<rect x="5" y="5" width="14" height="14" rx="3"/><path d="M9 2v3m6-3v3m-6 14v3m6-3v3M2 9h3m-3 6h3m14-6h3m-3 6h3"/><rect x="9" y="9" width="6" height="6" rx="1"/>"#;
pub(super) const CUP: &str = r#"<path d="M4 10h13v4a6 6 0 0 1-6 6h-1a6 6 0 0 1-6-6Zm13 0h2a3 3 0 0 1 0 6h-2M7 6V3m4 3V3m4 3V3"/>"#;

pub(super) const DOWN: &str = r#"<path d="m6 9 6 6 6-6"/>"#;
pub(super) const UP: &str = r#"<path d="m6 15 6-6 6 6"/>"#;
pub(super) const NEXT: &str = r#"<path d="m9 6 6 6-6 6"/>"#;
pub(super) const TICK: &str = r#"<path d="m4.5 12 5 5 10-10"/>"#;
pub(super) const SHIELD: &str = r#"<path d="m12 2 8 3v6c0 5-3.6 8.5-8 11-4.4-2.5-8-6-8-11V5z"/><path d="m8.6 11.6 2.2 2.3 4.8-4.8"/>"#;
pub(super) const CLOSE: &str = r#"<path d="m6 6 12 12M6 18 18 6"/>"#;
pub(super) const FIND: &str = r#"<circle cx="10.5" cy="10.5" r="6.8"/><path d="m16 16 5 5"/>"#;
pub(super) const CUBE: &str = r#"<path d="m12 2 9 5v10l-9 5-9-5V7zM3 7l9 5 9-5M12 12v10"/>"#;
pub(super) const MINUS: &str = r#"<path d="M5 12h14"/>"#;
pub(super) const PLUS: &str = r#"<path d="M5 12h14m-7-7v14"/>"#;
pub(super) const CODE: &str = r#"<path d="m7 7-5 5 5 5M17 7l5 5-5 5M14 4l-4 16"/>"#;
pub(super) const EXTERNAL: &str =
    r#"<path d="M10 5H5a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-5M13 3h8v8m0-8L10 14"/>"#;

// Original 12-pixel tiles, projected onto the three faces of a grass block.
pub(super) const GRASS: &str = r##"
<path fill="#775035" d="M12 0 24 6v12l-12 6-12-6V6Z"/>
<g transform="matrix(1 .5 0 1 0 6)">
<path fill="#a5704a" d="M0 0h12v12H0Z"/>
<path fill="#805136" d="M1 4h2v2H1zm6 0h2v1H7zM5 7h3v2H5zM0 9h2v1H0zm9 1h2v2H9z"/>
<path fill="#c79060" d="M4 4h2v2H4zM2 7h2v1H2zm7-1h2v2H9zM3 10h3v1H3z"/>
<path fill="#977c68" d="M7 10h1v1H7zM1 6h1v1H1z"/>
<path fill="#568b2e" d="M0 0h12v3h-1v2H9V3H6V2H4v2H2V3H0Z"/>
<path fill="#77b63b" d="M0 0h12v2h-2v1H8V2H5V1H3v2H1V2H0Z"/>
</g>
<g transform="matrix(1 -.5 0 1 12 12)">
<path fill="#775036" d="M0 0h12v12H0Z"/>
<path fill="#563722" d="M0 6h2v2H0zm4-2h1v2H4zm2 3h2v2H6zM3 10h2v2H3zm6-6h2v2H9zm1 6h2v1h-2z"/>
<path fill="#966744" d="M1 4h2v1H1zM4 7h1v2H4zM1 9h1v2H1zm6-5h1v2H7zm1 6h1v2H8zm1-3h2v2H9z"/>
<path fill="#3c682a" d="M0 0h12v2h-2v2H8V3H6v2H4V3H1v1H0Z"/>
<path fill="#548f32" d="M0 0h12v1H9v2H8V2H6v1H4V2H2V1H1v2H0Z"/>
</g>
<g transform="matrix(1 .5 -1 .5 12 0)">
<path fill="#89c94c" d="M0 0h12v12H0Z"/>
<path fill="#70ae3a" d="M0 2h3v2H0zM5 0h2v2H5zM9 2h2v1H9zM4 5h2v2H4zM0 7h2v1H0zm6 2h3v1H6zm4-4h2v2h-2zm0 5h2v2h-2z"/>
<path fill="#a9dc60" d="M2 0h2v2H2zM6 3h2v1H6zM2 5h1v2H2zM7 6h2v2H7zM3 9h2v2H3zM0 11h2v1H0zm10-3h2v1h-2Z"/>
</g>"##;

// Neutral face while the active skin is loading or unavailable.
pub(super) const AVATAR: &str = r##"
<path fill="#c9c9d2" d="M0 0h24v24H0z"/>
<path fill="#656575" d="M0 0h24v12h-3V9h-6V6H9v3H3v3H0z"/>
<path fill="#383842" d="M3 12h6v3H3zm12 0h6v3h-6zM9 18h6v3H9z"/>"##;

pub(super) fn icon(body: &str, size: f32) -> Ui<'static> {
    stroke_icon(body, size, "#b4b4bd")
}

pub(super) fn accent(body: &str, size: f32) -> Ui<'static> {
    stroke_icon(body, size, "#fafafa")
}

fn stroke_icon(body: &str, size: f32, stroke: &str) -> Ui<'static> {
    let stroke = if matches!(body, MARK | MS | PLAY | GRASS | AVATAR) {
        "none"
    } else {
        stroke
    };
    let xml = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="{stroke}" stroke-linejoin="round" stroke-linecap="round" stroke-width="1.75">{body}</svg>"#
    );
    svg(svg::Handle::from_memory(xml.into_bytes()))
        .width(size)
        .height(size)
        .into()
}

pub(in crate::app) fn window_icon() -> Option<window::Icon> {
    let bytes = include_bytes!("../../../assets/minerust.ico");
    let icon = image::load_from_memory_with_format(bytes, image::ImageFormat::Ico)
        .ok()?
        .into_rgba8();
    let (width, height) = icon.dimensions();
    window::icon::from_rgba(icon.into_raw(), width, height).ok()
}
