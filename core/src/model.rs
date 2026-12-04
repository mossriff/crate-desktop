use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A song in the library (a Navidrome/Subsonic "child" entry).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_id: String,
    /// the main artist's id, and every credited artist ("A feat. B" lists both)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist_id: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub artists: Vec<ArtistRef>,
    pub duration: f64,
    pub cover_art: Option<String>,
    pub suffix: String,
    pub year: Option<i64>,
    pub track: Option<i64>,
    pub created: Option<String>,
    /// ReplayGain from the file's tags (dB, relative to -18 LUFS) and its peak (linear).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rg_gain: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rg_peak: Option<f32>,
}

fn s(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_string()
}

impl Track {
    pub fn from_json(v: &Value) -> Self {
        Track {
            id: s(v, "id"),
            title: s(v, "title"),
            artist: v["displayArtist"].as_str().map(str::to_string).unwrap_or_else(|| s(v, "artist")),
            album: s(v, "album"),
            album_id: s(v, "albumId"),
            artist_id: v["artistId"].as_str().filter(|x| !x.is_empty()).map(str::to_string),
            artists: v["artists"]
                .as_array()
                .map(|a| a.iter().filter_map(|x| Some(ArtistRef { id: x["id"].as_str()?.to_string(), name: x["name"].as_str()?.to_string() })).filter(|x| !x.id.is_empty() && !x.name.is_empty()).collect())
                .unwrap_or_default(),
            duration: v["duration"].as_f64().unwrap_or(0.0),
            cover_art: v["coverArt"].as_str().map(str::to_string),
            suffix: s(v, "suffix").to_lowercase(),
            year: v["year"].as_i64(),
            track: v["track"].as_i64(),
            created: v["created"].as_str().map(str::to_string),
            rg_gain: v["replayGain"]["trackGain"].as_f64().map(|x| x as f32),
            rg_peak: v["replayGain"]["trackPeak"].as_f64().map(|x| x as f32).filter(|p| *p > 0.0),
        }
    }

    /// The artist line cut into pieces, each with the artist it names: "A feat. B" gives
    /// [("A", a), (" feat. ", none), ("B", b)]. Without credited artists the whole line goes to
    /// the main artist.
    pub fn artist_parts(&self) -> Vec<(String, Option<String>)> {
        let line = &self.artist;
        let mut out: Vec<(String, Option<String>)> = vec![];
        let mut at = 0;
        for a in &self.artists {
            let Some(k) = line[at..].find(&a.name) else { continue };
            if k > 0 {
                out.push((line[at..at + k].to_string(), None));
            }
            out.push((a.name.clone(), Some(a.id.clone())));
            at += k + a.name.len();
        }
        if out.iter().all(|p| p.1.is_none()) {
            return vec![(line.clone(), self.artist_id.clone())];
        }
        if at < line.len() {
            out.push((line[at..].to_string(), None));
        }
        out
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct ArtistRef {
    pub id: String,
    pub name: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistSummary {
    pub id: String,
    pub name: String,
    pub song_count: u64,
    pub duration: f64,
    pub cover_art: Option<String>,
    /// when it was made (RFC 3339)
    pub created: Option<String>,
}

/// Where a playlist found online lives.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum PlSource {
    Deezer,
    Youtube,
}

/// A playlist found online (Deezer or YouTube), before it's saved to your library.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WebPlaylist {
    pub source: PlSource,
    pub id: String,
    pub title: String,
    /// who made it
    pub owner: String,
    pub cover: Option<String>,
    /// number of songs, when known
    pub count: Option<u64>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub comment: Option<String>,
    pub cover_art: Option<String>,
    pub tracks: Vec<Track>,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct AlbumSummary {
    pub id: String,
    pub name: String,
    pub artist: String,
    pub artist_id: Option<String>,
    pub cover_art: Option<String>,
    pub song_count: u64,
    pub duration: f64,
    pub year: Option<i64>,
    pub created: Option<String>,
}

impl AlbumSummary {
    pub fn from_json(v: &Value) -> Self {
        AlbumSummary {
            id: s(v, "id"),
            name: v["name"].as_str().or(v["title"].as_str()).unwrap_or_default().to_string(),
            artist: v["displayArtist"].as_str().map(str::to_string).unwrap_or_else(|| s(v, "artist")),
            artist_id: v["artistId"].as_str().map(str::to_string),
            cover_art: v["coverArt"].as_str().map(str::to_string),
            song_count: v["songCount"].as_u64().unwrap_or(0),
            duration: v["duration"].as_f64().unwrap_or(0.0),
            year: v["year"].as_i64(),
            created: v["created"].as_str().map(str::to_string),
        }
    }
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ArtistSummary {
    pub id: String,
    pub name: String,
    pub album_count: u64,
    pub cover_art: Option<String>,
}

impl ArtistSummary {
    pub fn from_json(v: &Value) -> Self {
        ArtistSummary {
            id: s(v, "id"),
            name: s(v, "name"),
            album_count: v["albumCount"].as_u64().unwrap_or(0),
            cover_art: v["coverArt"].as_str().map(str::to_string),
        }
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySearch {
    pub songs: Vec<Track>,
    pub albums: Vec<AlbumSummary>,
    pub artists: Vec<ArtistSummary>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artist_parts_link_each_credited_artist() {
        let v = serde_json::json!({"artist": "femtanyl feat. zombAe", "artistId": "f",
            "artists": [{"id": "f", "name": "femtanyl"}, {"id": "z", "name": "zombAe"}]});
        let t = Track::from_json(&v);
        assert_eq!(t.artist_parts(), vec![
            ("femtanyl".into(), Some("f".into())), (" feat. ".into(), None), ("zombAe".into(), Some("z".into()))]);
        // names that aren't in the line: the whole line goes to the main artist
        let t = Track { artist: "Someone".into(), artist_id: Some("s".into()), artists: vec![ArtistRef { id: "x".into(), name: "Other".into() }], ..Default::default() };
        assert_eq!(t.artist_parts(), vec![("Someone".into(), Some("s".into()))]);
        let t = Track { artist: "Nobody".into(), ..Default::default() };
        assert_eq!(t.artist_parts(), vec![("Nobody".into(), None)]);
    }
}
