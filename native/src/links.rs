//! Clickable names: an artist or album name that opens its page, wherever a song is shown.
use crate::model::{Model, Route};
use crate::theme::text;
use crate_core::model::Track;
use gpui::{div, prelude::*, ClickEvent, ElementId, Entity, SharedString};

/// A name that opens `route` when clicked (plain text without one).
pub fn link(id: impl Into<ElementId>, label: impl Into<SharedString>, route: Option<Route>, model: Entity<Model>) -> gpui::Stateful<gpui::Div> {
    let has = route.is_some();
    div()
        .id(id)
        .min_w_0()
        .truncate()
        .when(has, |d| d.cursor_pointer().hover(|s| s.text_color(text()).underline()))
        .child(label.into())
        .on_click(move |_: &ClickEvent, _, cx| {
            if let Some(r) = route.clone() {
                cx.stop_propagation();
                model.update(cx, |m, cx| m.go(r, cx));
            }
        })
}

/// A song's artist line, each credited artist opening their own page ("A feat. B").
/// `key` makes the element ids unique among the rows it's used in.
pub fn artist_line(key: impl Into<SharedString>, t: &Track, model: &Entity<Model>) -> gpui::Div {
    let key: SharedString = key.into();
    let parts = t.artist_parts();
    let last = parts.len().saturating_sub(1);
    div().flex().min_w_0().overflow_hidden().whitespace_nowrap().children(parts.into_iter().enumerate().map(|(j, (label, id))| {
        let el = link(ElementId::named_usize(key.clone(), j), label, id.map(Route::Artist), model.clone());
        // earlier names keep their size, the last one shortens with "…"
        if j == last { el } else { el.flex_none() }
    }))
}

/// The album name of a song, opening the album.
pub fn album_link(id: impl Into<ElementId>, t: &Track, model: &Entity<Model>) -> gpui::Stateful<gpui::Div> {
    let route = (!t.album_id.is_empty()).then(|| Route::Album(t.album_id.clone()));
    link(id, t.album.clone(), route, model.clone())
}
