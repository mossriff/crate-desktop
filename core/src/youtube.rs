//! YouTube Music: search for songs the catalog doesn't have, read playlists, preview and
//! download. Search and playlists use the same requests music.youtube.com's own page makes (no
//! key needed); yt-dlp does the downloading and is the fallback for playlists.
//!
//! YouTube songs travel through crate as catalog songs (`DzTrack`) with `yt` set to the video,
//! so search rows, previews, "Add to playlist" and downloads all work the same way.
use crate::deezer::DzTrack;
use crate::model::{PlSource, WebPlaylist};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const API: &str = "https://music.youtube.com/youtubei/v1";
/// search filters (the `params` music.youtube.com sends for its Songs / Videos / Community
/// playlists tabs)
const SONGS: &str = "EgWKAQIIAWoMEA4QChADEAQQCRAF";
/// plain YouTube's "Videos only" filter (YouTube Music only knows music uploads)
const VIDEOS: &str = "EgIQAQ==";
const PLAYLISTS: &str = "EgeKAQQoAEABagwQDhAKEAMQBBAJEAU=";

fn http() -> &'static reqwest::blocking::Client {
    static HTTP: std::sync::OnceLock<reqwest::blocking::Client> = std::sync::OnceLock::new();
    HTTP.get_or_init(|| {
        reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent("Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0")
            .build()
            .expect("http client")
    })
}

fn call(endpoint: &str, body: Value) -> Result<Value> {
    let mut b = json!({ "context": { "client": { "clientName": "WEB_REMIX", "clientVersion": "1.20241127.01.00", "hl": "en", "gl": "US" } } });
    if let (Some(o), Some(extra)) = (b.as_object_mut(), body.as_object()) {
        o.extend(extra.clone());
    }
    let r = http()
        .post(format!("{API}/{endpoint}?prettyPrint=false"))
        .header("Origin", "https://music.youtube.com")
        .json(&b)
        .send()
        .context("YouTube didn't answer")?;
    if !r.status().is_success() {
        bail!("YouTube: {}", r.status());
    }
    Ok(r.json()?)
}

/// Every value under `key`, anywhere in `v` (YouTube's answers nest them deeply and the
/// nesting changes now and then; the items themselves stay the same).
fn find_all<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                if k == key {
                    out.push(x);
                } else {
                    find_all(x, key, out);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| find_all(x, key, out)),
        _ => {}
    }
}

fn items(v: &Value) -> Vec<&Value> {
    let mut out = vec![];
    find_all(v, "musicResponsiveListItemRenderer", &mut out);
    out
}

/// A list row's columns, each as its text runs (text, browse id).
fn columns(it: &Value) -> Vec<Vec<(String, Option<String>)>> {
    let flex = it["flexColumns"].as_array().into_iter().flatten().map(|c| &c["musicResponsiveListItemFlexColumnRenderer"]);
    let fixed = it["fixedColumns"].as_array().into_iter().flatten().map(|c| &c["musicResponsiveListItemFixedColumnRenderer"]);
    flex.chain(fixed)
        .map(|c| {
            c["text"]["runs"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|r| (r["text"].as_str().unwrap_or_default().to_string(), r["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str().map(str::to_string)))
                .collect()
        })
        .collect()
}

/// The biggest picture of a row or header, and a small one for lists.
fn thumbs(v: &Value) -> (Option<String>, Option<String>) {
    let mut found = vec![];
    find_all(v, "thumbnails", &mut found);
    let Some(list) = found.first().and_then(|t| t.as_array()) else { return (None, None) };
    let url = |t: &Value| t["url"].as_str().map(str::to_string);
    let big = list.last().and_then(url).map(|u| bigger(&u));
    (big, list.first().and_then(url))
}

/// Ask for a larger version of a YouTube Music picture ("…=w60-h60-l90-rj" → 544 px).
fn bigger(u: &str) -> String {
    match u.rfind('=') {
        Some(k) if u.contains("googleusercontent.com") => format!("{}=w544-h544-l90-rj", &u[..k]),
        _ => u.to_string(),
    }
}

fn parse_duration(s: &str) -> Option<f64> {
    let parts: Vec<&str> = s.trim().split(':').collect();
    if parts.len() < 2 || parts.len() > 3 || !parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) {
        return None;
    }
    Some(parts.iter().fold(0.0, |acc, p| acc * 60.0 + p.parse::<f64>().unwrap_or(0.0)))
}

/// A stable catalog id for a video (Deezer's ids are far smaller, so they never collide).
pub fn track_id(video: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in video.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
    h | (1 << 63)
}

/// Make a catalog song for a video.
fn song(video: &str, title: String, artist: String, album: String, duration: f64, thumbs: (Option<String>, Option<String>), guessed: bool) -> DzTrack {
    DzTrack {
        id: track_id(video),
        title,
        duration,
        preview: Some(format!("yt:{video}")),
        artist,
        artist_id: None,
        album,
        album_id: None,
        cover: thumbs.0,
        cover_small: thumbs.1,
        yt: Some(video.to_string()),
        guessed,
    }
}

/// A song row from a search or a playlist: title, then "artist(s) • album • 3:45" (songs) or
/// "channel • views • 3:45" (videos), in one or more columns.
/// `video`: whether it's a video (title and artist need guessing); None = tell from the row.
fn song_from(it: &Value, video: Option<bool>) -> Option<DzTrack> {
    let is_video = video;
    let video = it["playlistItemData"]["videoId"].as_str().or_else(|| {
        let mut v = vec![];
        find_all(it, "watchEndpoint", &mut v);
        v.first().and_then(|w| w["videoId"].as_str())
    })?;
    let cols = columns(it);
    let title = cols.first()?.first()?.0.clone();
    // the rest, split into groups at the " • " separators
    let mut groups: Vec<Vec<(String, Option<String>)>> = vec![vec![]];
    for col in cols.iter().skip(1) {
        if !groups.last().unwrap().is_empty() {
            groups.push(vec![]);
        }
        for r in col {
            if r.0.trim() == "•" {
                groups.push(vec![]);
            } else {
                groups.last_mut().unwrap().push(r.clone());
            }
        }
    }
    groups.retain(|g| !g.is_empty());
    let text = |g: &Vec<(String, Option<String>)>| g.iter().map(|r| r.0.as_str()).collect::<String>().trim().to_string();
    let duration = groups.iter().rev().find_map(|g| parse_duration(&text(g))).unwrap_or(0.0);
    let is_album = |g: &&Vec<(String, Option<String>)>| g.iter().any(|r| r.1.as_deref().is_some_and(|b| b.starts_with("MPRE")));
    let album = groups.iter().find(is_album).map(text).unwrap_or_default();
    // the first group is who made it; songs mark artists with links, videos the channel
    let artist = groups.first().filter(|g| !is_album(g) && parse_duration(&text(g)).is_none()).map(text).unwrap_or_default();
    if is_video.unwrap_or(album.is_empty()) {
        let (a, t) = clean_video(&title, &artist);
        return Some(song(video, t, a, String::new(), duration, thumbs(it), true));
    }
    Some(song(video, title, artist, album, duration, thumbs(it), false))
}

/// How many of the search's words a song has (in its title, artist or album), 0–1.
fn relevance(q: &str, t: &DzTrack) -> f32 {
    const FILLER: [&str; 12] = ["the", "an", "on", "of", "in", "to", "and", "by", "feat", "ft", "with", "for"];
    let words = |s: &str| {
        s.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() > 1 && !FILLER.contains(w))
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    let want = words(q);
    if want.is_empty() {
        return 1.0;
    }
    let have = words(&format!("{} {} {}", t.title, t.artist, t.album));
    want.iter().filter(|w| have.contains(w)).count() as f32 / want.len() as f32
}

/// Search YouTube Music for songs and for videos (uploads that aren't released music, where
/// niche songs often live). The ones matching more of the search come first; on a tie, songs
/// before videos.
pub fn search(q: &str) -> Result<Vec<DzTrack>> {
    let songs = call("search", json!({ "query": q, "params": SONGS }))?;
    let mut out: Vec<DzTrack> = items(&songs).into_iter().filter_map(|it| song_from(it, Some(false))).collect();
    if let Ok(v) = videos(q) {
        for t in v {
            // hour-long mixes and loops aren't songs
            if t.duration > 0.0 && t.duration < 20.0 * 60.0 && !out.iter().any(|o| o.id == t.id) {
                out.push(t);
            }
        }
    }
    // steps of a quarter, so small differences keep YouTube's own order
    out.sort_by_key(|t| std::cmp::Reverse((relevance(q, t) * 4.0).floor() as u32));
    Ok(out)
}

/// Search plain YouTube for videos.
fn videos(q: &str) -> Result<Vec<DzTrack>> {
    let r = http()
        .post("https://www.youtube.com/youtubei/v1/search?prettyPrint=false")
        .json(&json!({ "context": { "client": { "clientName": "WEB", "clientVersion": "2.20241126.01.00", "hl": "en", "gl": "US" } }, "query": q, "params": VIDEOS }))
        .send()?
        .error_for_status()?;
    let v: Value = r.json()?;
    let mut found = vec![];
    find_all(&v, "videoRenderer", &mut found);
    let runs = |v: &Value| v["runs"].as_array().into_iter().flatten().filter_map(|r| r["text"].as_str()).collect::<String>();
    Ok(found
        .into_iter()
        .filter_map(|it| {
            let video = it["videoId"].as_str()?;
            let (artist, title) = clean_video(&runs(&it["title"]), &runs(&it["ownerText"]));
            let duration = it["lengthText"]["simpleText"].as_str().and_then(parse_duration).unwrap_or(0.0);
            Some(song(video, title, artist, String::new(), duration, thumbs(it), true))
        })
        .collect())
}

/// Search community playlists.
pub fn search_playlists(q: &str) -> Result<Vec<WebPlaylist>> {
    let v = call("search", json!({ "query": q, "params": PLAYLISTS }))?;
    Ok(items(&v)
        .into_iter()
        .filter_map(|it| {
            let id = it["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str()?;
            let cols = columns(it);
            let title = cols.first()?.first()?.0.clone();
            let owner = cols.get(1).and_then(|c| c.first()).map(|r| r.0.clone()).unwrap_or_default();
            Some(WebPlaylist { source: PlSource::Youtube, id: id.trim_start_matches("VL").to_string(), title, owner, cover: thumbs(it).0, count: None })
        })
        .collect())
}

/// A playlist's details and songs (up to `max`).
pub fn playlist(id: &str, max: usize) -> Result<(WebPlaylist, Vec<DzTrack>)> {
    match browse_playlist(id, max) {
        Ok(r) if !r.1.is_empty() => Ok(r),
        _ => ytdlp_playlist(id, max),
    }
}

fn browse_playlist(id: &str, max: usize) -> Result<(WebPlaylist, Vec<DzTrack>)> {
    let first = call("browse", json!({ "browseId": format!("VL{id}") }))?;
    let mut header = vec![];
    find_all(&first, "musicResponsiveHeaderRenderer", &mut header);
    find_all(&first, "musicDetailHeaderRenderer", &mut header);
    let h = header.first().copied().unwrap_or(&Value::Null);
    let runs = |v: &Value| v["runs"].as_array().into_iter().flatten().filter_map(|r| r["text"].as_str()).collect::<String>();
    let mut out: Vec<DzTrack> = items(&first).into_iter().filter_map(|it| song_from(it, None)).collect();
    let mut page = first.clone();
    // more songs come in pages
    while out.len() < max {
        let mut tokens = vec![];
        find_all(&page, "continuationCommand", &mut tokens);
        let mut next = tokens.first().and_then(|c| c["token"].as_str()).map(str::to_string);
        if next.is_none() {
            let mut old = vec![];
            find_all(&page, "nextContinuationData", &mut old);
            next = old.first().and_then(|c| c["continuation"].as_str()).map(str::to_string);
        }
        let Some(token) = next else { break };
        page = call("browse", json!({ "continuation": token }))?;
        let more: Vec<DzTrack> = items(&page).into_iter().filter_map(|it| song_from(it, None)).collect();
        if more.is_empty() {
            break;
        }
        out.extend(more);
    }
    out.truncate(max);
    let pl = WebPlaylist {
        source: PlSource::Youtube,
        id: id.to_string(),
        title: runs(&h["title"]),
        owner: h["facepile"]["avatarStackViewModel"]["text"]["content"].as_str().map(str::to_string).unwrap_or_else(|| runs(&h["straplineTextOne"])).trim().to_string(),
        cover: thumbs(h).0,
        count: Some(out.len() as u64),
    };
    Ok((pl, out))
}

fn ytdlp_playlist(id: &str, max: usize) -> Result<(WebPlaylist, Vec<DzTrack>)> {
    let out = Command::new(ytdlp())
        .env("PATH", crate::setup::child_path())
        .args(["--flat-playlist", "-J", "--playlist-end", &max.to_string()])
        .arg(format!("https://www.youtube.com/playlist?list={id}"))
        .stderr(Stdio::null())
        .output()
        .context("couldn't start yt-dlp")?;
    let v: Value = serde_json::from_slice(&out.stdout).context("YouTube couldn't open this playlist")?;
    let tracks = v["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let video = e["id"].as_str()?;
            let title = e["title"].as_str()?; // deleted / private videos have none
            let channel = e["channel"].as_str().or(e["uploader"].as_str()).unwrap_or_default();
            let (artist, title) = clean_video(title, channel);
            let thumb = e["thumbnails"].as_array().and_then(|t| t.last()).and_then(|t| t["url"].as_str()).map(str::to_string);
            Some(song(video, title, artist, String::new(), e["duration"].as_f64().unwrap_or(0.0), (thumb.clone(), thumb), true))
        })
        .collect::<Vec<_>>();
    let pl = WebPlaylist {
        source: PlSource::Youtube,
        id: id.to_string(),
        title: v["title"].as_str().unwrap_or("YouTube playlist").to_string(),
        owner: v["channel"].as_str().or(v["uploader"].as_str()).unwrap_or_default().to_string(),
        cover: v["thumbnails"].as_array().and_then(|t| t.last()).and_then(|t| t["url"].as_str()).map(str::to_string),
        count: Some(tracks.len() as u64),
    };
    Ok((pl, tracks))
}

/// The playlist id in a YouTube / YouTube Music link ("…?list=PL…").
pub fn playlist_id_in(s: &str) -> Option<String> {
    let s = s.trim();
    if !(s.contains("youtube.com/") || s.contains("youtu.be/")) {
        return None;
    }
    let k = s.find("list=")? + 5;
    let id: String = s[k..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect();
    // "RD…" lists are YouTube's endless auto-mixes, not playlists
    (!id.is_empty() && !id.starts_with("RD")).then_some(id)
}

/// The video id in a YouTube link ("watch?v=…", "youtu.be/…").
pub fn video_id_in(s: &str) -> Option<String> {
    let s = s.trim();
    let k = if let Some(k) = s.find("youtu.be/") {
        k + 9
    } else if s.contains("youtube.com/") {
        s.find("v=")? + 2
    } else {
        return None;
    };
    let id: String = s[k..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect();
    (id.len() == 11).then_some(id)
}

/// One video, for a pasted link.
pub fn video(id: &str) -> Result<DzTrack> {
    let v = call("player", json!({ "videoId": id }))?;
    let d = &v["videoDetails"];
    let title = d["title"].as_str().context("YouTube couldn't find this video")?;
    let channel = d["author"].as_str().unwrap_or_default();
    let (artist, title) = clean_video(title, channel);
    let dur = d["lengthSeconds"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    Ok(song(id, title, artist, String::new(), dur, thumbs(d), true))
}

/// Guess artist and title from a video's title and channel: "Artist - Song (Official Video)"
/// on any channel, or "Song" on the artist's own ("Artist - Topic", "ArtistVEVO").
pub fn clean_video(title: &str, channel: &str) -> (String, String) {
    const NOISE: [&str; 15] = ["official", "video", "audio", "lyric", "lyrics", "visualizer", "visualiser", "music video", "mv", "m/v", "hd", "4k", "hq", "remastered video", "full song"];
    let mut t = title.to_string();
    // drop bracketed notes that only describe the upload
    for (open, close) in [('(', ')'), ('[', ']'), ('【', '】'), ('「', '」')] {
        let mut out = String::new();
        let mut rest = t.as_str();
        while let Some(a) = rest.find(open) {
            let Some(b) = rest[a..].find(close) else { break };
            let inner = rest[a + open.len_utf8()..a + b].to_lowercase();
            out.push_str(&rest[..a]);
            if !(NOISE.iter().any(|n| inner.split(|c: char| !c.is_alphanumeric() && c != '/').any(|w| w == *n) || inner.contains(n) && n.contains(' '))) {
                out.push_str(&rest[a..a + b + close.len_utf8()]);
            }
            rest = &rest[a + b + close.len_utf8()..];
        }
        out.push_str(rest);
        t = out;
    }
    let t = t.split(" | ").next().unwrap_or(&t).trim().to_string();
    let channel = channel.trim().trim_end_matches(" - Topic").trim_end_matches("VEVO").trim_end_matches(" Official").trim().to_string();
    for sep in [" - ", " – ", " — ", " ~ "] {
        if let Some((a, s)) = t.split_once(sep) {
            let (a, s) = (a.trim(), s.trim().trim_matches(|c| c == '"' || c == '\'' || c == '“' || c == '”'));
            if !a.is_empty() && !s.is_empty() {
                return (a.to_string(), s.to_string());
            }
        }
    }
    (channel, t.trim_matches(|c| c == '"' || c == '“' || c == '”').to_string())
}

fn ytdlp() -> PathBuf {
    crate::setup::tool_path("yt-dlp").unwrap_or_else(|| "yt-dlp".into())
}

/// 30 seconds of a video's audio as MP3, from a bit into the song, for previews. (YouTube
/// refuses its audio to anything but yt-dlp, so yt-dlp cuts the clip; it takes a few seconds.)
pub fn preview_mp3(video: &str) -> Result<Vec<u8>> {
    let dir = std::env::temp_dir().join(format!("crate-preview-{}-{video}", std::process::id()));
    let r = clip(video, &dir, "*40-70").or_else(|_| clip(video, &dir, "*0-30")); // short songs: the start
    let _ = std::fs::remove_dir_all(&dir);
    r
}

fn clip(video: &str, dir: &Path, section: &str) -> Result<Vec<u8>> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir)?;
    let out = Command::new(ytdlp())
        .env("PATH", crate::setup::child_path())
        .args(["-f", "bestaudio", "--no-playlist", "--no-warnings", "-q", "--download-sections", section, "-o"])
        .arg(dir.join("clip.%(ext)s"))
        .arg(format!("https://www.youtube.com/watch?v={video}"))
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .context("couldn't start yt-dlp")?;
    let file = std::fs::read_dir(dir)?.filter_map(|e| e.ok()).map(|e| e.path()).find(|p| p.file_stem().is_some_and(|s| s == "clip"));
    let Some(file) = file.filter(|_| out.status.success()) else {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("{}", err.lines().rev().find(|l| l.contains("ERROR")).unwrap_or("YouTube wouldn't play this one").trim_start_matches("ERROR: "));
    };
    // the player reads MP3 (YouTube sends Opus)
    let mp3 = Command::new(crate::setup::tool_path("ffmpeg").unwrap_or_else(|| "ffmpeg".into()))
        .env("PATH", crate::setup::child_path())
        .args(["-nostdin", "-loglevel", "error", "-i"])
        .arg(&file)
        .args(["-vn", "-c:a", "libmp3lame", "-b:a", "160k", "-f", "mp3", "-"])
        .stderr(Stdio::null())
        .output()
        .context("couldn't start ffmpeg")?
        .stdout;
    if mp3.len() < 50_000 {
        bail!("YouTube wouldn't play this one");
    }
    Ok(mp3)
}

/// Download a video's audio into `dir` (as it comes: Opus in WebM or AAC in M4A, no
/// re-encoding). `progress` gets 0–100.
pub fn download(video: &str, dir: &Path, mut progress: impl FnMut(f64)) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let mut child = Command::new(ytdlp())
        .env("PATH", crate::setup::child_path())
        .args(["-f", "bestaudio", "--no-playlist", "--no-warnings", "--newline", "--progress", "--progress-template", "download:pct %(progress._percent_str)s", "--print", "after_move:filepath", "-o"])
        .arg(dir.join("%(id)s.%(ext)s"))
        .arg(format!("https://www.youtube.com/watch?v={video}"))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("couldn't start yt-dlp")?;
    let stderr = child.stderr.take().unwrap();
    let err = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = BufReader::new(stderr).read_to_string(&mut s);
        s
    });
    let mut path = None;
    for line in BufReader::new(child.stdout.take().unwrap()).lines() {
        let Ok(line) = line else { break };
        if let Some(p) = line.strip_prefix("pct ") {
            if let Ok(x) = p.trim().trim_end_matches('%').parse::<f64>() {
                progress(x);
            }
        } else if !line.trim().is_empty() && Path::new(line.trim()).exists() {
            path = Some(PathBuf::from(line.trim()));
        }
    }
    let ok = child.wait()?.success();
    let err = err.join().unwrap_or_default();
    match path {
        Some(p) if ok => Ok(p),
        _ => bail!("{}", err.lines().rev().find(|l| l.contains("ERROR")).unwrap_or("YouTube download failed").trim_start_matches("ERROR: ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_titles_become_artist_and_title() {
        assert_eq!(clean_video("Boards of Canada - Olson (Official Video)", "Warp Records"), ("Boards of Canada".into(), "Olson".into()));
        assert_eq!(clean_video("Olson", "Boards of Canada - Topic"), ("Boards of Canada".into(), "Olson".into()));
        assert_eq!(clean_video("Song Name [HD]", "SomeoneVEVO"), ("Someone".into(), "Song Name".into()));
        // a bracket that's part of the title stays
        assert_eq!(clean_video("Artist - Song (feat. Other)", "x"), ("Artist".into(), "Song (feat. Other)".into()));
        assert_eq!(clean_video("Artist - Song (Lyrics) | 2019", "x"), ("Artist".into(), "Song".into()));
    }

    #[test]
    fn links() {
        assert_eq!(playlist_id_in("https://music.youtube.com/playlist?list=PLabc_-1&si=x").as_deref(), Some("PLabc_-1"));
        assert_eq!(playlist_id_in("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=RDdQw4w9WgXcQ"), None);
        assert_eq!(video_id_in("https://youtu.be/dQw4w9WgXcQ?t=3").as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(video_id_in("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=x").as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(video_id_in("not a link"), None);
        assert!(track_id("dQw4w9WgXcQ") > 1 << 62);
    }

    /// Talks to YouTube: `cargo test -p crate-core -- --ignored youtube`
    #[test]
    #[ignore]
    fn youtube_live() {
        let r = search("boards of canada olson").unwrap();
        let first = &r[0];
        assert_eq!(first.title, "Olson");
        assert_eq!(first.artist, "Boards of Canada");
        assert!(!first.album.is_empty() && first.duration > 60.0, "{first:?}");
        let pls = search_playlists("radiohead").unwrap();
        // a long one, to page through
        let (_, many) = playlist(&search_playlists("top 500 songs of all time").unwrap()[0].id, 300).unwrap();
        eprintln!("long playlist: {} songs", many.len());
        assert!(many.len() > 100);
        assert!(!pls.is_empty());
        let (pl, songs) = playlist(&pls[0].id, 300).unwrap();
        assert!(!pl.title.is_empty() && !songs.is_empty(), "{pl:?}");
        eprintln!("{} by {}: {} songs, first {:?}", pl.title, pl.owner, songs.len(), songs[0]);
        // preview and download of a short video
        let mp3 = preview_mp3(&first.yt.clone().unwrap()).unwrap();
        assert!(crate::decoder(std::io::Cursor::new(mp3)).is_ok());
        let dir = std::env::temp_dir().join(format!("crate-yt-test-{}", std::process::id()));
        let mut seen = 0.0;
        let f = download(first.yt.as_deref().unwrap(), &dir, |p| seen = p).unwrap();
        eprintln!("downloaded {} ({} bytes), progress reached {seen}", f.display(), std::fs::metadata(&f).unwrap().len());
        assert!(seen >= 99.0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
