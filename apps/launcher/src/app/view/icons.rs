use super::{Ui, svg, window};

pub(super) const PAUSE: &str = r#"<path stroke-width="3.5" d="M8 5v14M16 5v14"/>"#;
pub(super) const RESUME: &str = r#"<path d="M6 4v16l14-8Z"/>"#;

pub(super) const JOURNAL: &str = r#"<path d="M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2ZM7 9l3 3-3 3m6 0h4"/>"#;
pub(super) const COPY: &str = r#"<rect x="8" y="8" width="13" height="13" rx="2"/><path d="M16 5V4a1 1 0 0 0-1-1H5a2 2 0 0 0-2 2v10a1 1 0 0 0 1 1h1"/>"#;
pub(super) const LIBRARY: &str =
    r#"<path d="m12 3 10 5-10 5L2 8zM2 12l10 5 10-5M2 16l10 5 10-5"/>"#;
pub(super) const DOWNLOAD: &str =
    r##"<path stroke="#28180c" stroke-width="2.2" d="M12 3v12m-5-5 5 5 5-5M4 16v4h16v-4"/>"##;
pub(super) const TRASH: &str = r#"<path d="M3 6h18M9 6V3h6v3m-10 0 1 14h12l1-14m-9 4v6m4-6v6"/>"#;
pub(super) const MARK: &str = r##"<path fill="#ffce88" d="M12 0 23 6 12 12 1 6Z"/><path fill="#ff9752" d="M1 7 11.5 13v11L1 18Z"/><path fill="#e46139" d="M12.5 13 23 7v11l-10.5 6Z"/><path fill="#10141e" d="m4 10 5 2.8v5L7 16.7v-2l-1-.55v2L4 15Z"/>"##;
pub(super) const FOLDER: &str = r#"<path d="M3 6a2 2 0 0 1 2-2h5l2 3h7a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"/><path d="M3 10h18"/>"#;
pub(super) const SETTINGS: &str = r#"<path d="M4 7h3m5 0h8M4 17h8m5 0h3"/><circle cx="9.5" cy="7" r="2.5"/><circle cx="14.5" cy="17" r="2.5"/>"#;
pub(super) const MS: &str = r##"<path fill="#f35325" d="M1 1h10v10H1Z"/><path fill="#81bc06" d="M13 1h10v10H13Z"/><path fill="#05a6f0" d="M1 13h10v10H1Z"/><path fill="#ffba08" d="M13 13h10v10H13Z"/>"##;
pub(super) const PLAY: &str =
    r##"<path d="M5 4Q5 1 8 3L21 11Q23 12 21 13L8 21Q5 23 5 20Z" fill="#251a14"/>"##;
pub(super) const RELOAD: &str = r#"<path d="M20 5v6h-6m6 0a8 8 0 1 0-1.6 6"/>"#;
pub(super) const BACK: &str = r#"<path d="m11 5-7 7 7 7M4 12h16"/>"#;
pub(super) const MEMORY: &str = r#"<rect x="5" y="5" width="14" height="14" rx="3"/><path d="M9 2v3m6-3v3m-6 14v3m6-3v3M2 9h3m-3 6h3m14-6h3m-3 6h3"/><rect x="9" y="9" width="6" height="6" rx="1"/>"#;
pub(super) const CUP: &str = r#"<path d="M4 10h13v4a6 6 0 0 1-6 6h-1a6 6 0 0 1-6-6Zm13 0h2a3 3 0 0 1 0 6h-2M7 6V3m4 3V3m4 3V3"/>"#;

pub(super) const PAD: &str = r#"<path d="M7.5 5.5h9c2.8 0 3.8 2.8 4.7 7.5.9 5.3-.1 6-1.6 6-2 0-3.3-3.6-5.8-3.6h-3.6C7.7 15.4 6.4 19 4.4 19c-1.5 0-2.5-.7-1.6-6 .9-4.7 1.9-7.5 4.7-7.5Z"/><path d="M6 10.6h4m-2-2v4m7-1.1h.3m2-2.2h.3"/>"#;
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

// A tiny independent landscape on the version selector, drawn on a 24 px grid.
pub(super) const LAND: &str = r##"
<defs><clipPath id="frame"><rect width="24" height="24" rx="4"/></clipPath></defs>
<g clip-path="url(#frame)">
<path fill="#9582c8" d="M0 0h24v24H0z"/>
<path fill="#f69789" d="M0 5h9V4h7v1h8v13H0z"/>
<path fill="#ffbf74" d="M0 9h15V7h9v10H0z"/>
<path fill="#fff3b1" d="M13 5h5v5h-5z"/>
<path fill="#6167aa" d="M0 8h5V6h3v2h2v2h2v2h7v-2h3V8h2v13H0z"/>
<path fill="#ebbbce" d="M4 8h1V6h3v2h2v2H8V9H6v1H4z"/>
<path fill="#334a78" d="M0 11h6v1h3v2h9v-2h6v10H0z"/>
<path fill="#5a99b6" d="M5 15h15v9H5z"/>
<path fill="#ffca84" d="M11 15h5v1h-5zm-1 2h4v1h-4zm3 2h4v1h-4z"/>
<path fill="#143857" d="M0 15h8v1h2v1H7v2h4v1h3v4H0zm24-1h-5v2h-3v1h4v2h-2v2h-2v3h8z"/>
<path fill="#172845" d="M2 7h1v2h1v2h1v2H4v1h2v2H4v2H2v-2H0V9h2zm18-1h1v2h1v2h1v2h-1v1h2v3h-5v-2h-2v-1h2v-1h-1v-2h1V8h1z"/>
</g>"##;

pub(super) fn icon(body: &str, size: f32) -> Ui<'static> {
    stroke_icon(body, size, "#bac5d9")
}

pub(super) fn accent(body: &str, size: f32) -> Ui<'static> {
    stroke_icon(body, size, "#ffb56a")
}

fn stroke_icon(body: &str, size: f32, stroke: &str) -> Ui<'static> {
    let stroke = if matches!(body, MARK | MS | PLAY | LAND) {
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
    let mut px = vec![0u8; 32 * 32 * 4];
    for y in 0i32..32 {
        for x in 0i32..32 {
            let d = (x - 16).abs();
            if d > 14 || y < d / 2 + 1 || y > 31 - d / 2 {
                continue;
            }
            let i = ((y * 32 + x) * 4) as usize;
            let col = if y < 16 - d / 2 {
                [255, 206, 136, 255]
            } else if x < 16 {
                [255, 151, 82, 255]
            } else {
                [228, 97, 57, 255]
            };
            px[i..i + 4].copy_from_slice(&col);
        }
    }
    window::icon::from_rgba(px, 32, 32).ok()
}
