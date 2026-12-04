//! Suggested songs at the end of a playlist: songs by artists like the ones in it. Ones you
//! have come first and are added straight away; the rest preview, and download when added.
use super::overlay::{drag_ghost, item, DragItem, MenuItem};
use super::search::green;
use super::*;
use crate::catalog::RecState;
use crate::links::link;
use crate_core::deezer::DzTrack;

impl Shell {
    /// Rows for the suggestions (a heading first); the list makes each as tall as its own rows.
    /// They're only looked up once scrolled into view (the list calls `load_recs`).
    pub(super) fn rec_rows(&mut self, pid: &str, cov: f32, show_album: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let m = self.model.read(cx);
        let has_songs = m.cache.get(pid).is_some_and(|p| !p.tracks.is_empty());
        let state = m.recs.get(pid).cloned();
        let loaded = matches!(state, Some(RecState::Done(_)));
        let pid_s = pid.to_string();
        let heading = div()
            .size_full()
            .flex()
            .items_end()
            .gap_3()
            .px_3()
            .pb_1p5()
            .child(div().text_lg().font_weight(FontWeight::BOLD).child("Recommended"))
            .child(div().flex_1().min_w_0().truncate().pb(px(2.)).text_sm().text_color(dim()).child(if has_songs { "Based on the artists in this playlist" } else { "" }))
            .when(loaded, |d| {
                d.child(
                    div()
                        .id("recs-refresh")
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .px_3()
                        .py_1()
                        .rounded_full()
                        .text_sm()
                        .text_color(dim())
                        .cursor_pointer()
                        .hover(|s| s.bg(hover()).text_color(text()))
                        .child(icon(IconName::RotateCw, 14., dim()))
                        .child("Show others")
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            let pid = pid_s.clone();
                            this.model.update(cx, |m, cx| m.refresh_recs(&pid, cx));
                        })),
                )
            })
            .into_any_element();
        let note = |s: String| div().size_full().flex().items_center().px_3().text_sm().text_color(dim()).child(s).into_any_element();
        let mut out = vec![div().into_any_element(), heading];
        match state {
            _ if !has_songs => out.push(note("Add a few songs and crate suggests more like them.".into())),
            None | Some(RecState::Loading) => out.push(note("Finding songs\u{2026}".into())),
            Some(RecState::Failed(e)) => out.push(note(format!("Couldn't find suggestions: {e}"))),
            Some(RecState::Done(v)) if v.is_empty() => out.push(note("No suggestions right now.".into())),
            Some(RecState::Done(v)) => {
                // the ones you have first
                let mut list: Vec<DzTrack> = v.to_vec();
                list.sort_by_key(|t| !matches!(m.owned.get(&t.id), Some(Some(_))));
                let list = Arc::new(list);
                let (covers, previewing, model, shell) = (m.covers.clone(), m.previewing, self.model.clone(), cx.entity());
                let loading = !m.preview_playing();
                for (i, t) in list.iter().enumerate() {
                    let lib = m.owned.get(&t.id).cloned().flatten();
                    out.push(rec_row(i, t, lib, list.clone(), pid, previewing == Some(t.id), loading, cov, show_album, &covers, &model, &shell));
                }
            }
        }
        out
    }
}

#[allow(clippy::too_many_arguments)]
fn rec_row(
    i: usize,
    t: &DzTrack,
    lib: Option<crate_core::model::Track>,
    list: Arc<Vec<DzTrack>>,
    pid: &str,
    pv: bool,
    loading: bool,
    cov: f32,
    show_album: bool,
    covers: &crate::covers::Covers,
    model: &Entity<Model>,
    shell: &Entity<Shell>,
) -> AnyElement {
    let has = lib.is_some();
    // play it if you have it, else the 30-second preview
    let play = {
        let (model, list) = (model.clone(), list.clone());
        move |cx: &mut App| {
            model.update(cx, |m, cx| {
                if has {
                    m.preview.stop();
                    m.play_owned(&list, i, cx)
                } else {
                    m.toggle_preview(&list[i], cx)
                }
            })
        }
    };
    let (play1, play2) = (play.clone(), play);
    let add = {
        let (model, pid, t) = (model.clone(), pid.to_string(), t.clone());
        move |cx: &mut App| model.update(cx, |m, cx| m.add_rec(&pid, t.clone(), cx))
    };
    let add2 = add.clone();
    let (t_menu, shell_menu, lib_menu) = (t.clone(), shell.clone(), lib.clone());
    div()
        .id(SharedString::from(format!("rec-{}", t.id)))
        .group("recrow")
        .size_full()
        .flex()
        .items_center()
        .gap_3p5()
        .px_3()
        .rounded_lg()
        .hover(|s| s.bg(hover()))
        .on_drag(DragItem::new(Payload::Dz(vec![t.clone()])), |d, _, _, cx| drag_ghost(d, cx))
        // where the playlist's rows have their number, so the covers line up
        .child(div().w(px(36.)).flex_none())
        .child(
            div()
                .relative()
                .flex_none()
                .child(cover_el(covers.get_url(t.cover_small.as_deref().or(t.cover.as_deref())), cov, 4.))
                .child(
                    div()
                        .id(("rec-play", i))
                        .absolute()
                        .inset_0()
                        .rounded(px(4.))
                        .bg(veil(0x88))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .when(!pv, |d| d.invisible().group_hover("recrow", |s| s.visible()))
                        .tooltip(tip(if has { "Play" } else if pv { "Stop preview" } else { "30-second preview" }))
                        .child(if has {
                            icon(IconName::Play, 16., text()).into_any_element()
                        } else if pv && loading {
                            spinner(format!("rec-load-{}", t.id), 16., accent())
                        } else {
                            icon(IconName::Headphones, 16., if pv { accent() } else { text() }).into_any_element()
                        })
                        .on_click(move |_: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            play1(cx);
                        }),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().truncate().font_weight(FontWeight::MEDIUM).text_color(if pv { accent() } else { text() }).child(t.title.clone()))
                .child(div().flex().text_sm().text_color(dim()).child(link(("rec-artist", i), t.artist.clone(), crate::catalog::dz_artist_route(t), model.clone()))),
        )
        .when(show_album, |d| {
            d.child(div().flex_1().min_w_0().flex().text_sm().text_color(dim()).child(link(("rec-album", i), t.album.clone(), crate::catalog::dz_album_route(t), model.clone())))
        })
        .child(
            div()
                .w(px(22.))
                .flex_none()
                .flex()
                .justify_center()
                .when(has, |d| d.child(div().id(("rec-own", i)).tooltip(tip("In your library")).child(icon(IconName::CircleCheck, 16., green())))),
        )
        .child(div().w(px(56.)).flex_none().text_sm().text_color(faint()).flex().justify_end().child(fmt_time(t.duration)))
        .child(
            div()
                .id(("rec-add", i))
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .px_3()
                .py_1()
                .rounded_full()
                .border_1()
                .border_color(line())
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .hover(|s| s.bg(hover()).border_color(dim()))
                .tooltip(tip(if has { "Add to this playlist" } else { "Download it and add it to this playlist" }))
                .child(icon(IconName::Plus, 14., text()))
                .child("Add")
                .on_click(move |_: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    add(cx);
                }),
        )
        .on_mouse_down(MouseButton::Right, move |ev: &MouseDownEvent, _, cx| {
            let (t, lib, add) = (t_menu.clone(), lib_menu.clone(), add2.clone());
            shell_menu.update(cx, |s, cx| {
                let mut items = vec![item(IconName::Plus, "Add to this playlist", move |_, _, cx| add(cx))];
                if let Some(lt) = lib {
                    items.extend(Shell::queue_items(vec![lt]));
                } else {
                    let tp = t.clone();
                    items.push(item(IconName::Headphones, if pv { "Stop preview" } else { "Preview 30 s" }, move |s, _, cx| {
                        let tp = tp.clone();
                        s.model.update(cx, |m, cx| m.toggle_preview(&tp, cx));
                    }));
                }
                items.push(MenuItem::Sep);
                items.extend(s.add_items(Payload::Dz(vec![t]), has, cx));
                s.open_menu(ev.position, items, cx);
            });
        })
        .on_click(move |ev: &ClickEvent, _, cx| {
            if ev.click_count() >= 2 {
                play2(cx);
            }
        })
        .into_any_element()
}
