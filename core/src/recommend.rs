//! Song suggestions for a playlist: songs by artists similar to the ones in it (Deezer's "fans
//! also like"), favouring artists several of the playlist's artists point to.
use crate::deezer::{Deezer, DzTrack};
use crate::library::norm;
use crate::model::Track;
use anyhow::Result;
use std::collections::{HashMap, HashSet};

/// How many suggestions to make.
pub const COUNT: usize = 10;

/// A small, seedable shuffle (a different `round` gives different picks among equals).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// The playlist's artists, most frequent first (every credited artist counts).
pub fn seed_artists(tracks: &[Track]) -> Vec<String> {
    let mut count: HashMap<String, (usize, String)> = HashMap::new();
    for t in tracks {
        let names: Vec<String> = t.artist_parts().into_iter().filter(|p| p.1.is_some()).map(|p| p.0).collect();
        let names = if names.is_empty() { vec![t.artist.clone()] } else { names };
        for n in names.into_iter().filter(|n| !n.trim().is_empty()) {
            count.entry(n.to_lowercase()).or_insert((0, n)).0 += 1;
        }
    }
    let mut v: Vec<(usize, String)> = count.into_values().collect();
    v.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    v.into_iter().map(|x| x.1).collect()
}

/// Suggest songs for a playlist. `round` varies the picks (for "show others"); `hidden` are
/// catalog songs not to suggest again.
pub fn for_playlist(dz: &Deezer, tracks: &[Track], round: u64, hidden: &HashSet<u64>) -> Result<Vec<DzTrack>> {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15 ^ round.wrapping_mul(0x2545_f491_4f6c_dd1d) | 1);
    let mut seeds = seed_artists(tracks);
    // the main few, plus a couple of others so a big playlist's quieter corners count too
    let rest = seeds.split_off(seeds.len().min(4));
    seeds.extend(rest.iter().enumerate().filter(|_| rng.next() % 3 == 0).map(|x| x.1.clone()).take(2));
    if seeds.is_empty() {
        return Ok(vec![]);
    }
    let in_playlist: HashSet<(String, String)> = tracks.iter().map(|t| (norm(&t.title), t.artist.to_lowercase())).collect();
    let mine: HashSet<String> = seed_artists(tracks).iter().map(|a| a.to_lowercase()).collect();

    // each seed's catalog id, then the artists their fans also like
    let found: Vec<(u64, Vec<(u64, String)>)> = std::thread::scope(|s| {
        let hs: Vec<_> = seeds
            .iter()
            .map(|name| {
                s.spawn(move || -> Option<(u64, Vec<(u64, String)>)> {
                    let list = dz.search_artists(name).ok()?;
                    let low = name.to_lowercase();
                    let a = list.iter().find(|a| a.name.to_lowercase() == low)?;
                    let related = dz.related_artists(a.id).unwrap_or_default().into_iter().map(|r| (r.id, r.name)).collect();
                    Some((a.id, related))
                })
            })
            .collect();
        hs.into_iter().filter_map(|h| h.join().ok().flatten()).collect()
    });
    // score: how many seeds point to an artist, earlier in their lists counting more
    let mut score: HashMap<u64, (f32, String)> = HashMap::new();
    for (_, related) in &found {
        for (k, (id, name)) in related.iter().enumerate() {
            if mine.contains(&name.to_lowercase()) {
                continue; // already in the playlist: not a discovery
            }
            score.entry(*id).or_insert((0.0, name.clone())).0 += 1.0 / (1.0 + k as f32 * 0.15);
        }
    }
    let mut artists: Vec<(u64, f32)> = score.into_iter().map(|(id, (s, _))| (id, s + (rng.next() % 100) as f32 / 400.0)).collect();
    artists.sort_by(|a, b| b.1.total_cmp(&a.1));
    artists.truncate(12);
    // a little of the playlist's own artists too: their popular songs it doesn't have yet
    let own: Vec<u64> = found.iter().map(|f| f.0).take(2).collect();

    let mut picks: Vec<(f32, DzTrack)> = std::thread::scope(|s| {
        let hs: Vec<_> = artists
            .iter()
            .map(|&(id, sc)| (id, sc))
            .chain(own.iter().map(|&id| (id, 0.6)))
            .map(|(id, sc)| s.spawn(move || dz.artist_top(id, 5).unwrap_or_default().into_iter().enumerate().map(|(k, t)| (sc - k as f32 * 0.2, t)).collect::<Vec<_>>()))
            .collect();
        hs.into_iter().filter_map(|h| h.join().ok()).flatten().collect()
    });
    for p in picks.iter_mut() {
        p.0 += (rng.next() % 100) as f32 / 150.0;
    }
    picks.sort_by(|a, b| b.0.total_cmp(&a.0));
    // remixes, edits and live takes only when the playlist has that kind of thing already
    const VERSIONS: [&str; 4] = ["remix", "edit)", "live", "radio edit"];
    let allowed: Vec<&str> = VERSIONS.iter().copied().filter(|v| tracks.iter().any(|t| t.title.to_lowercase().contains(v))).collect();
    let version_ok = |title: &str| {
        let low = title.to_lowercase();
        VERSIONS.iter().all(|v| !low.contains(v) || allowed.contains(v))
    };
    let mut out: Vec<DzTrack> = vec![];
    let mut per_artist: HashMap<String, usize> = HashMap::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for (_, t) in picks {
        let key = (norm(&t.title), t.artist.to_lowercase());
        if hidden.contains(&t.id) || in_playlist.contains(&key) || !version_ok(&t.title) || !seen.insert(key) {
            continue;
        }
        let n = per_artist.entry(t.artist.to_lowercase()).or_insert(0);
        if *n >= 2 {
            continue;
        }
        *n += 1;
        out.push(t);
        if out.len() >= COUNT {
            break;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_count_every_credited_artist() {
        let t = |a: &str, parts: &[(&str, &str)]| Track {
            artist: a.into(),
            artists: parts.iter().map(|(id, n)| crate::model::ArtistRef { id: id.to_string(), name: n.to_string() }).collect(),
            ..Default::default()
        };
        let list = vec![t("A feat. B", &[("a", "A"), ("b", "B")]), t("A", &[("a", "A")]), t("C", &[])];
        assert_eq!(seed_artists(&list), vec!["A".to_string(), "B".to_string(), "C".to_string()]);
    }

    /// Talks to Deezer: `cargo test -p crate-core -- --ignored recommend`
    #[test]
    #[ignore]
    fn recommend_live() {
        let t = |a: &str, title: &str| Track { artist: a.into(), title: title.into(), ..Default::default() };
        let list = vec![t("Radiohead", "Reckoner"), t("Radiohead", "Nude"), t("Portishead", "Roads"), t("Massive Attack", "Teardrop")];
        let dz = Deezer::new();
        let a = for_playlist(&dz, &list, 0, &HashSet::new()).unwrap();
        for s in &a {
            eprintln!("{} — {}", s.artist, s.title);
        }
        assert!(a.len() >= 8);
        assert!(!a.iter().any(|s| s.title == "Reckoner"));
        let b = for_playlist(&dz, &list, 1, &a.iter().map(|s| s.id).collect()).unwrap();
        assert!(!b.iter().any(|s| a.iter().any(|x| x.id == s.id)), "hidden ones come back");
    }
}
