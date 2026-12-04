//! Search, the online catalog (Deezer), "do I already own this?", downloads and adding songs to
//! playlists. UI-free: these are `Model` methods the pages call.
use crate::model::{list_key, Model, Panel, Route};
use crate_core::deezer::{DzAlbum, DzArtist, DzTrack};
use crate_core::downloads::{Job, Limiter, Status};
use crate_core::library::find_song;
use crate_core::model::{PlSource, Track, WebPlaylist};
use crate_core::player::Action;
use gpui::{Context, Task};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SearchKind {
    Track,
    Album,
    Artist,
    Playlist,
}

impl SearchKind {
    pub fn parse(s: &str) -> Self {
        match s {
            "album" => SearchKind::Album,
            "artist" => SearchKind::Artist,
            "playlist" => SearchKind::Playlist,
            _ => SearchKind::Track,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            SearchKind::Track => "track",
            SearchKind::Album => "album",
            SearchKind::Artist => "artist",
            SearchKind::Playlist => "playlist",
        }
    }
}

pub enum Results {
    Tracks(Arc<Vec<DzTrack>>),
    Albums(Arc<Vec<DzAlbum>>),
    Artists(Arc<Vec<DzArtist>>),
    Playlists(Arc<Vec<WebPlaylist>>),
    Failed(String),
}

/// Suggested songs for a playlist.
#[derive(Clone)]
pub enum RecState {
    Loading,
    Done(Arc<Vec<DzTrack>>),
    Failed(String),
}

/// YouTube results for a song search.
#[derive(Clone)]
pub enum YtState {
    Searching,
    Done(Arc<Vec<DzTrack>>),
    Failed(String),
}

/// Something being added to a playlist / downloaded (from a menu or a drag).
#[derive(Clone, Debug)]
pub enum Payload {
    /// Catalog songs: downloaded if needed, then added.
    Dz(Vec<DzTrack>),
    /// A whole catalog album.
    DzAlbum(u64),
    /// Songs already in the library.
    Lib(Vec<Track>),
}

impl Payload {
    pub fn label(&self) -> String {
        match self {
            Payload::Dz(t) if t.len() == 1 => t[0].title.clone(),
            Payload::Lib(t) if t.len() == 1 => t[0].title.clone(),
            Payload::Dz(t) => format!("{} songs", t.len()),
            Payload::Lib(t) => format!("{} songs", t.len()),
            Payload::DzAlbum(_) => "Album".into(),
        }
    }
}

#[derive(Clone)]
pub struct Toast {
    pub text: String,
    pub bad: bool,
}

pub fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.)
}

/// Redraw once a second while the downloads panel shows a live countdown or progress.
pub fn ticker(cx: &mut Context<Model>) -> Task<()> {
    cx.spawn(async move |this, cx| loop {
        cx.background_executor().timer(Duration::from_secs(1)).await;
        let r = this.update(cx, |m, cx| {
            let live = m.jobs.iter().any(|j| j.status.active()) || m.limiter.as_ref().and_then(|l| l.paused_until).is_some();
            if m.panel == Panel::Downloads && live {
                cx.notify();
            }
            // Settings shows the loudness scan's progress
            if m.route == crate::model::Route::Settings && (crate_core::loudness::progress().1 > 0 || matches!(m.fix, crate::prefs::Fix::Working)) {
                cx.notify();
            }
            if m.route == crate::model::Route::Import && m.import.working() {
                cx.notify();
            }
        });
        if r.is_err() {
            break;
        }
    })
}

impl Model {
    pub fn toast(&mut self, text: impl Into<String>, bad: bool, cx: &mut Context<Self>) {
        self.toast_seq += 1;
        let seq = self.toast_seq;
        self.toast = Some(Toast { text: text.into(), bad });
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(3200)).await;
            let _ = this.update(cx, |m, cx| {
                if m.toast_seq == seq {
                    m.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn active_downloads(&self) -> usize {
        self.jobs.iter().filter(|j| j.status.active()).count()
    }

    pub(crate) fn set_jobs(&mut self, mut jobs: Vec<Job>, limiter: Limiter, cx: &mut Context<Self>) {
        jobs.sort_by(|a, b| b.created.partial_cmp(&a.created).unwrap_or(std::cmp::Ordering::Equal));
        self.skew = now() - limiter.now;
        self.jobs = jobs;
        self.limiter = Some(limiter);
        cx.notify();
    }

    /// A download landed in the library: refresh whatever shows it.
    pub(crate) fn download_finished(&mut self, job: Job, cx: &mut Context<Self>) {
        self.owned.remove(&job.track.id);
        self.cache.remove("__library");
        self.albums.clear();
        self.artists = None;
        self.reload_playlists(cx);
        for pid in &job.playlists {
            if self.cache.contains_key(pid) {
                self.load_list(pid.clone(), cx);
            }
        }
        if list_key(&self.route, self.lib_tab).as_deref() == Some("__library") {
            self.load_route(cx);
        }
        let mut recheck = vec![job.track.clone()];
        if let Some(Results::Tracks(t)) = &self.results {
            recheck.extend(t.iter().cloned());
        }
        self.check_owned(recheck, cx);
    }

    // ------------------------------------------------------------ search
    pub fn set_search_kind(&mut self, k: SearchKind, cx: &mut Context<Self>) {
        self.search_kind = k;
        self.persist("searchKind", json!(k.as_str()));
        let q = self.search_q.clone();
        self.run_search(q, cx);
    }

    /// Keep a search in the recent list (newest first, no repeats, at most 12).
    pub fn remember_search(&mut self, q: &str, cx: &mut Context<Self>) {
        let q = q.trim();
        if q.chars().count() < 2 {
            return;
        }
        let low = q.to_lowercase();
        self.search_history.retain(|h| h.to_lowercase() != low);
        self.search_history.insert(0, q.to_string());
        self.search_history.truncate(12);
        self.persist("searchHistory", serde_json::json!(self.search_history));
        cx.notify();
    }

    pub fn forget_search(&mut self, q: &str, cx: &mut Context<Self>) {
        self.search_history.retain(|h| h != q);
        self.persist("searchHistory", serde_json::json!(self.search_history));
        cx.notify();
    }

    pub fn clear_search_history(&mut self, cx: &mut Context<Self>) {
        self.search_history.clear();
        self.persist("searchHistory", serde_json::json!(self.search_history));
        cx.notify();
    }

    pub fn run_search(&mut self, q: String, cx: &mut Context<Self>) {
        let q = q.trim().to_string();
        self.persist("searchQ", json!(q));
        self.search_q = q.clone();
        self.search_seq += 1;
        let seq = self.search_seq;
        self.yt_results = None;
        if q.is_empty() {
            self.results = None;
            self.lib_matches = None;
            self.searching = false;
            cx.notify();
            return;
        }
        // a pasted playlist link opens the playlist; a video link shows that video
        if let Some(id) = crate_core::youtube::playlist_id_in(&q) {
            self.searching = false;
            return self.go(Route::WebPlaylist(PlSource::Youtube, id), cx);
        }
        if let Some(id) = crate_core::deezer::playlist_id_in(&q) {
            self.searching = false;
            return self.go(Route::WebPlaylist(PlSource::Deezer, id), cx);
        }
        if let Some(video) = crate_core::youtube::video_id_in(&q) {
            self.results = Some(Results::Tracks(Arc::new(vec![])));
            self.lib_matches = None;
            self.searching = false;
            self.yt_results = Some(YtState::Searching);
            cx.notify();
            cx.spawn(async move |this, cx| {
                let r = cx.background_executor().spawn(async move { crate_core::youtube::video(&video) }).await;
                let _ = this.update(cx, |m, cx| {
                    if m.search_seq == seq {
                        m.got_youtube(r.map(|t| vec![t]), cx);
                    }
                });
            })
            .detach();
            return;
        }
        self.searching = true;
        cx.notify();
        let (dz, c, kind) = (self.dz.clone(), self.client.clone(), self.search_kind);
        cx.spawn(async move |this, cx| {
            let (res, mine) = cx
                .background_executor()
                .spawn(async move {
                    let res = match kind {
                        SearchKind::Track => dz.search_tracks(&q).map(|v| Results::Tracks(Arc::new(v))),
                        SearchKind::Album => dz.search_albums(&q).map(|v| Results::Albums(Arc::new(v))),
                        SearchKind::Artist => dz.search_artists(&q).map(|v| Results::Artists(Arc::new(v))),
                        SearchKind::Playlist => {
                            let q2 = q.clone();
                            let yt = std::thread::spawn(move || crate_core::youtube::search_playlists(&q2));
                            let d = dz.search_playlists(&q);
                            let y = yt.join().unwrap_or_else(|_| Err(anyhow::anyhow!("YouTube search failed")));
                            match (d, y) {
                                (Err(e), Err(_)) => Err(e),
                                (d, y) => {
                                    // both sources, taking turns
                                    let (d, y) = (d.unwrap_or_default(), y.unwrap_or_default());
                                    let mut all = vec![];
                                    for k in 0..d.len().max(y.len()) {
                                        all.extend(d.get(k).cloned());
                                        all.extend(y.get(k).cloned());
                                    }
                                    Ok(Results::Playlists(Arc::new(all)))
                                }
                            }
                        }
                    }
                    .unwrap_or_else(|e| Results::Failed(format!("{e:#}")));
                    (res, c.search_library(&q).ok())
                })
                .await;
            let _ = this.update(cx, |m, cx| {
                if m.search_seq != seq {
                    return; // a newer search is on its way
                }
                if let Results::Tracks(t) = &res {
                    m.check_owned(t.to_vec(), cx);
                    // nothing in the catalog: try YouTube
                    if t.is_empty() {
                        m.search_youtube(cx);
                    }
                }
                m.results = Some(res);
                m.lib_matches = mine;
                m.searching = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// Suggest songs for a playlist (once its songs are loaded; kept until refreshed).
    pub fn load_recs(&mut self, pid: &str, cx: &mut Context<Self>) {
        if self.recs.contains_key(pid) {
            return;
        }
        let Some(pl) = self.cache.get(pid).cloned() else { return };
        if pl.tracks.is_empty() {
            return; // nothing to go on yet
        }
        self.recs.insert(pid.to_string(), RecState::Loading);
        let (dz, round, hidden, pid) = (self.dz.clone(), self.rec_round.get(pid).copied().unwrap_or(0), self.rec_hidden.get(pid).cloned().unwrap_or_default(), pid.to_string());
        cx.spawn(async move |this, cx| {
            let r = cx.background_executor().spawn(async move { crate_core::recommend::for_playlist(&dz, &pl.tracks, round, &hidden) }).await;
            let _ = this.update(cx, |m, cx| {
                let st = match r {
                    Ok(v) => {
                        m.check_owned(v.clone(), cx);
                        RecState::Done(Arc::new(v))
                    }
                    Err(e) => RecState::Failed(format!("{e:#}")),
                };
                m.recs.insert(pid, st);
                cx.notify();
            });
        })
        .detach();
    }

    /// Other suggestions: the shown ones aren't suggested again.
    pub fn refresh_recs(&mut self, pid: &str, cx: &mut Context<Self>) {
        if let Some(RecState::Done(v)) = self.recs.remove(pid) {
            self.rec_hidden.entry(pid.to_string()).or_default().extend(v.iter().map(|t| t.id));
        }
        *self.rec_round.entry(pid.to_string()).or_insert(0) += 1;
        self.load_recs(pid, cx);
        cx.notify();
    }

    /// Add a suggestion to its playlist (downloading it if you don't have it).
    pub fn add_rec(&mut self, pid: &str, t: DzTrack, cx: &mut Context<Self>) {
        if let Some(RecState::Done(v)) = self.recs.get(pid) {
            let rest: Vec<DzTrack> = v.iter().filter(|x| x.id != t.id).cloned().collect();
            self.recs.insert(pid.to_string(), RecState::Done(Arc::new(rest)));
        }
        self.rec_hidden.entry(pid.to_string()).or_default().insert(t.id);
        let payload = match self.owned.get(&t.id).cloned().flatten() {
            Some(lib) => Payload::Lib(vec![lib]),
            None => Payload::Dz(vec![t]),
        };
        self.add_to(Some(pid.to_string()), payload, cx);
    }

    /// Look the current search up on YouTube too.
    pub fn search_youtube(&mut self, cx: &mut Context<Self>) {
        let (q, seq) = (self.search_q.clone(), self.search_seq);
        if q.is_empty() {
            return;
        }
        self.yt_results = Some(YtState::Searching);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let r = cx.background_executor().spawn(async move { crate_core::youtube::search(&q) }).await;
            let _ = this.update(cx, |m, cx| {
                if m.search_seq == seq {
                    m.got_youtube(r, cx);
                }
            });
        })
        .detach();
    }

    fn got_youtube(&mut self, r: anyhow::Result<Vec<DzTrack>>, cx: &mut Context<Self>) {
        self.yt_results = Some(match r {
            Ok(t) => {
                self.check_owned(t.clone(), cx);
                YtState::Done(Arc::new(t))
            }
            Err(e) => YtState::Failed(format!("{e:#}")),
        });
        cx.notify();
    }

    /// Load a playlist found online (at most 500 songs).
    pub fn load_web_playlist(&mut self, src: PlSource, id: String, cx: &mut Context<Self>) {
        let key = (src, id.clone());
        if let Some(p) = self.web_playlists.get(&key) {
            let t = p.1.clone();
            return self.check_owned(t, cx);
        }
        let dz = self.dz.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    match src {
                        PlSource::Deezer => dz.playlist(&id, 500),
                        PlSource::Youtube => crate_core::youtube::playlist(&id, 500),
                    }
                })
                .await;
            let _ = this.update(cx, |m, cx| {
                match r {
                    Ok(p) => {
                        m.check_owned(p.1.clone(), cx);
                        m.web_playlists.insert(key, Arc::new(p));
                    }
                    Err(e) => m.toast(format!("Couldn't open the playlist: {e:#}"), true, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Save an online playlist as one of yours: with the songs you have, and (`download`)
    /// downloading the rest.
    pub fn save_web_playlist(&mut self, key: (PlSource, String), download: bool, cx: &mut Context<Self>) {
        let Some(p) = self.web_playlists.get(&key).cloned() else { return };
        let (pl, tracks) = (&p.0, &p.1);
        if tracks.iter().any(|t| !self.owned.contains_key(&t.id)) {
            return self.toast("Still checking which songs you have. Try again in a moment.", false, cx);
        }
        let have: Vec<Track> = tracks.iter().filter_map(|t| self.owned.get(&t.id).cloned().flatten()).collect();
        let payload = if download {
            Payload::Dz(tracks.to_vec())
        } else if have.is_empty() {
            return self.toast("You don't have any of these songs yet", false, cx);
        } else {
            Payload::Lib(have)
        };
        self.create_playlist(pl.title.clone(), Some(payload), true, cx);
    }

    /// Work out which catalog songs are already in the library (8 lookups at a time).
    pub fn check_owned(&mut self, tracks: Vec<DzTrack>, cx: &mut Context<Self>) {
        let need: Vec<DzTrack> = tracks.into_iter().filter(|t| !self.owned.contains_key(&t.id)).collect();
        if need.is_empty() {
            return;
        }
        let c = self.client.clone();
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move {
                    let mut out = vec![];
                    // many songs (a playlist): one look at the whole library instead of a search each
                    if need.len() > 40 {
                        if let Ok(idx) = crate_core::library::Index::load(&c) {
                            return need.iter().map(|t| (t.id, idx.find(&t.title, &t.artist, t.duration))).collect();
                        }
                    }
                    for chunk in need.chunks(8) {
                        let part: Vec<(u64, Option<Track>)> = std::thread::scope(|s| {
                            let hs: Vec<_> = chunk.iter().map(|t| s.spawn(|| (t.id, find_song(&c, &t.title, &t.artist, t.duration)))).collect();
                            hs.into_iter().filter_map(|h| h.join().ok()).collect()
                        });
                        out.extend(part);
                    }
                    out
                })
                .await;
            let _ = this.update(cx, |m, cx| {
                for (id, t) in found {
                    m.owned.insert(id, t);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Play the owned songs of a catalog list, starting from `start` (if it's owned).
    pub fn play_owned(&mut self, list: &[DzTrack], start: usize, cx: &mut Context<Self>) {
        if self.route == crate::model::Route::Search {
            let q = self.search_q.clone();
            self.remember_search(&q, cx);
        }
        let libs: Vec<Track> = list.iter().filter_map(|t| self.owned.get(&t.id).cloned().flatten()).collect();
        if libs.is_empty() {
            return self.toast("You don't have any of these yet. Add them to a playlist or download them first.", false, cx);
        }
        let first = list.get(start).and_then(|t| self.owned.get(&t.id).cloned().flatten()).and_then(|lt| libs.iter().position(|x| x.id == lt.id)).unwrap_or(0);
        self.send(Action::SetShuffle { on: false });
        self.play_tracks(libs, first, None, cx);
    }

    pub fn load_dz_album(&mut self, id: u64, cx: &mut Context<Self>) {
        let dz = self.dz.clone();
        cx.spawn(async move |this, cx| {
            let r = cx.background_executor().spawn(async move { dz.album(id) }).await;
            let _ = this.update(cx, |m, cx| {
                match r {
                    Ok(a) => {
                        m.check_owned(a.1.clone(), cx);
                        m.dz_albums.insert(id, Arc::new(a));
                    }
                    Err(e) => m.toast(format!("Couldn't load album: {e:#}"), true, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Open the catalog page of an artist from your library, found by name.
    pub fn open_dz_artist_named(&mut self, name: String, cx: &mut Context<Self>) {
        let dz = self.dz.clone();
        let n = name.clone();
        cx.spawn(async move |this, cx| {
            let r = cx.background_executor().spawn(async move { dz.search_artists(&n) }).await;
            let _ = this.update(cx, |m, cx| {
                let low = name.to_lowercase();
                match r {
                    Ok(list) => match list.iter().find(|a| a.name.to_lowercase() == low).or(list.first()) {
                        Some(a) => m.go(Route::DzArtist(a.id), cx),
                        None => m.toast(format!("Couldn't find {name} online"), true, cx),
                    },
                    Err(e) => m.toast(format!("Couldn't search: {e:#}"), true, cx),
                }
            });
        })
        .detach();
    }

    pub fn load_dz_artist(&mut self, id: u64, cx: &mut Context<Self>) {
        let dz = self.dz.clone();
        cx.spawn(async move |this, cx| {
            let r = cx.background_executor().spawn(async move { dz.artist(id) }).await;
            let _ = this.update(cx, |m, cx| {
                match r {
                    Ok(a) => {
                        m.check_owned(a.1.clone(), cx);
                        m.dz_artists.insert(id, Arc::new(a));
                    }
                    Err(e) => m.toast(format!("Couldn't load artist: {e:#}"), true, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Play (or stop) the 30-second preview of a catalog song. Pauses the main player.
    pub fn toggle_preview(&mut self, t: &DzTrack, cx: &mut Context<Self>) {
        if self.previewing == Some(t.id) {
            self.preview.stop();
            return;
        }
        let Some(url) = t.preview.clone().filter(|u| !u.is_empty()) else {
            return self.toast("No preview available for this one", false, cx);
        };
        if self.player_state.playing {
            self.send(Action::Pause);
        }
        let v = if self.player_state.muted { 0.0 } else { self.player_state.volume };
        self.preview.play(t.id, &url, (v * v).max(0.05)); // same loudness curve as the player
        self.previewing = Some(t.id);
        self.preview_started = None;
        self.toast(format!("Preview: {} (30 s)", t.title), false, cx);
    }

    // ------------------------------------------------------------ adding & downloading
    fn playlist_name(&self, pid: &Option<String>) -> String {
        match pid {
            None => "your library".into(),
            Some(id) => self.playlists.iter().find(|p| &p.id == id).map(|p| p.name.clone()).unwrap_or_else(|| "playlist".into()),
        }
    }

    /// Add songs to a playlist (`None` = just get them into the library), downloading what's missing.
    pub fn add_to(&mut self, pid: Option<String>, payload: Payload, cx: &mut Context<Self>) {
        let name = self.playlist_name(&pid);
        match payload {
            Payload::Lib(tracks) => {
                let Some(pid) = pid else { return self.toast("Already in your library", false, cx) };
                let c = self.client.clone();
                let ids: Vec<String> = tracks.iter().map(|t| t.id.clone()).collect();
                let one = (tracks.len() == 1).then(|| tracks[0].title.clone());
                cx.spawn(async move |this, cx| {
                    let p2 = pid.clone();
                    let r = cx.background_executor().spawn(async move { c.playlist_add_many(&p2, &ids) }).await;
                    let _ = this.update(cx, |m, cx| match r {
                        Ok(0) => m.toast(format!("Already in {name}"), false, cx),
                        Ok(n) => {
                            let what = match (&one, n) {
                                (Some(t), 1) => format!("\u{201c}{t}\u{201d}"),
                                _ => format!("{n} songs"),
                            };
                            m.toast(format!("{what} \u{2192} {name}"), false, cx);
                            m.reload_playlists(cx);
                            m.load_list(pid, cx);
                        }
                        Err(e) => m.toast(format!("Couldn't add: {e:#}"), true, cx),
                    });
                })
                .detach();
            }
            Payload::DzAlbum(id) => {
                let dz = self.dz.clone();
                cx.spawn(async move |this, cx| {
                    let r = cx.background_executor().spawn(async move { dz.album(id) }).await;
                    let _ = this.update(cx, |m, cx| match r {
                        Ok((_, tracks)) => m.add_to(pid, Payload::Dz(tracks), cx),
                        Err(e) => m.toast(format!("Couldn't load album: {e:#}"), true, cx),
                    });
                })
                .detach();
            }
            Payload::Dz(tracks) => {
                if tracks.is_empty() {
                    return;
                }
                // one video whose name was guessed: check it first (the shell asks)
                if let [t] = tracks.as_slice() {
                    if t.guessed && !matches!(self.owned.get(&t.id), Some(Some(_))) {
                        self.name_wanted = Some((pid, t.clone()));
                        return cx.notify();
                    }
                }
                let Some(d) = self.downloads.clone() else { return self.toast("Downloads aren't available", true, cx) };
                let what = if tracks.len() == 1 { format!("\u{201c}{}\u{201d}", tracks[0].title) } else { format!("{} songs", tracks.len()) };
                d.add(tracks, pid);
                self.toast(format!("{what} \u{2192} {name}"), false, cx);
            }
        }
    }

    /// Make a playlist, then add `then` to it. `open`: show it afterwards (it's always shown
    /// when made empty).
    pub fn create_playlist(&mut self, name: String, then: Option<Payload>, open: bool, cx: &mut Context<Self>) {
        let c = self.client.clone();
        cx.spawn(async move |this, cx| {
            let n2 = name.clone();
            let r = cx.background_executor().spawn(async move { c.create_playlist(&n2) }).await;
            let _ = this.update(cx, |m, cx| match r {
                Ok(id) => {
                    m.toast(format!("Created \u{201c}{name}\u{201d}"), false, cx);
                    // make the new name known before add_to uses it in its message
                    m.playlists.push(crate_core::model::PlaylistSummary { id: id.clone(), name, song_count: 0, duration: 0., cover_art: None, created: None });
                    m.reload_playlists(cx);
                    let show = open || then.is_none();
                    if let Some(p) = then {
                        m.add_to(Some(id.clone()), p, cx);
                    }
                    if show {
                        m.go(Route::Playlist(id), cx);
                    }
                }
                Err(e) => m.toast(format!("Couldn't create playlist: {e:#}"), true, cx),
            });
        })
        .detach();
    }

    pub fn retry_download(&self, id: &str) {
        if let Some(d) = &self.downloads {
            d.retry(id);
        }
    }
    pub fn dismiss_download(&self, id: &str) {
        if let Some(d) = &self.downloads {
            d.dismiss(id);
        }
    }
    pub fn clear_downloads(&self) {
        if let Some(d) = &self.downloads {
            d.clear_finished();
        }
    }
}

/// Human status line for a download.
pub fn status_text(j: &Job, paused: bool) -> String {
    match j.status {
        Status::Queued if paused => "Waiting for search limit".into(),
        Status::Queued => "Queued".into(),
        Status::Searching => "Searching…".into(),
        Status::Downloading => match j.progress {
            Some(p) => format!("Downloading {}%", p.round()),
            None => "Downloading…".into(),
        },
        Status::Processing => "Tagging & filing…".into(),
        Status::Scanning => "Adding to library…".into(),
        Status::Done => "Done".into(),
        Status::Failed => "Failed".into(),
    }
}

/// Route for a catalog track's album/artist links.
pub fn dz_album_route(t: &DzTrack) -> Option<Route> {
    t.album_id.map(Route::DzAlbum)
}
pub fn dz_artist_route(t: &DzTrack) -> Option<Route> {
    t.artist_id.map(Route::DzArtist)
}
