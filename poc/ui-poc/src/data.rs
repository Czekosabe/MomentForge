//! Synthetic clip metadata for the UI performance proof of concept (Task 008, P01-H). Deterministic (seeded), no files, no private data.
//! EXPERIMENTAL; safe code only.

/// Game names used for the synthetic library (the filter and the folder/name generation use them).
pub const GAMES: [&str; 24] = [
    "Aeon Rally",
    "Brass Tactics",
    "Cobalt Siege",
    "Dune Runner",
    "Ember Arena",
    "Frost Outpost",
    "Gale Striker",
    "Harbor Hunt",
    "Iron Meridian",
    "Jade Circuit",
    "Krypton Drift",
    "Lumen Quest",
    "Mosaic Clash",
    "Nova Vanguard",
    "Orbit Pilot",
    "Pixel Bastion",
    "Quartz Raid",
    "Rift Walker",
    "Sable Racer",
    "Titan Forge",
    "Umbra Tactics",
    "Vector Peak",
    "Warden Isles",
    "Zenith Duel",
];

/// One synthetic clip (the metadata a library card shows).
#[derive(Debug, Clone)]
pub struct Clip {
    /// Stable id (index at generation time).
    pub id: u32,
    /// File name.
    pub name: String,
    /// Lower-case name + game for the search (precomputed so a search does not allocate per clip).
    pub key: String,
    /// Index into `GAMES`.
    pub game: u8,
    /// Folder index (synthetic).
    pub folder: u16,
    /// Seconds since 2020-01-01 00:00:00 (the capture time).
    pub ts: u32,
    /// File size in MiB.
    pub size_mb: u32,
    /// Duration in seconds.
    pub dur_s: u32,
    /// Video width / height / fps / codec index (0 H.264, 1 HEVC, 2 AV1).
    pub w: u16,
    /// Height.
    pub h: u16,
    /// Frames per second.
    pub fps: u16,
    /// Codec index.
    pub codec: u8,
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Civil date from days since 2020-01-01 (proleptic Gregorian; algorithm of H. Hinnant).
#[must_use]
pub fn civil(days: u32) -> (i32, u32, u32) {
    let z = i64::from(days) + 18_262 + 719_468; // 2020-01-01 is day 18262 since 1970-01-01
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((y + i64::from(m <= 2)) as i32, m, d)
}

/// `YYYY-MM-DD HH:MM:SS` of a `ts` value.
#[must_use]
pub fn date_text(ts: u32) -> String {
    let (y, m, d) = civil(ts / 86_400);
    let s = ts % 86_400;
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        s / 3600,
        (s / 60) % 60,
        s % 60
    )
}

/// Generates `n` clips deterministically from `seed` (about six years of recordings).
#[must_use]
pub fn generate(n: usize, seed: u64) -> Vec<Clip> {
    let mut rng = Rng(seed ^ 0x9E37_79B9_7F4A_7C15 | 1);
    let mut out = Vec::with_capacity(n);
    for id in 0..n {
        let game = rng.below(GAMES.len() as u64) as u8;
        let ts = rng.below(6 * 365 * 86_400) as u32;
        let dur_s = 15 + rng.below(1_800) as u32;
        let (w, h, fps) = match rng.below(10) {
            0 => (3840, 2160, 60),
            1..=6 => (1920, 1080, 60),
            7 | 8 => (1920, 1080, 30),
            _ => (2560, 1440, 60),
        };
        let codec = rng.below(3) as u8;
        let bitrate_mbps = 12 + rng.below(30) as u32;
        let size_mb = (u64::from(dur_s) * u64::from(bitrate_mbps) / 8) as u32 + 1;
        let (y, m, d) = civil(ts / 86_400);
        let s = ts % 86_400;
        let name = format!(
            "{} {y:04}-{m:02}-{d:02} {:02}-{:02}-{:02}.mp4",
            GAMES[game as usize],
            s / 3600,
            (s / 60) % 60,
            s % 60
        );
        let key = name.to_lowercase();
        out.push(Clip {
            id: id as u32,
            name,
            key,
            game,
            folder: rng.below(48) as u16,
            ts,
            size_mb,
            dur_s,
            w,
            h,
            fps,
            codec,
        });
    }
    out
}

/// Sort key of the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    /// By file name.
    Name,
    /// By capture time.
    Date,
    /// By file size.
    Size,
    /// By duration.
    Duration,
}

/// Search and filter state.
#[derive(Debug, Clone, Default)]
pub struct Query {
    /// Lower-case search text (substring of the name).
    pub text: String,
    /// Only this game.
    pub game: Option<u8>,
    /// Minimum size in MiB.
    pub min_size_mb: u32,
}

/// Indices (clip ids) that match `q`, in `order` (a permutation of all ids).
#[must_use]
pub fn filter(clips: &[Clip], order: &[u32], q: &Query) -> Vec<u32> {
    order
        .iter()
        .copied()
        .filter(|&i| {
            let c = &clips[i as usize];
            q.game.is_none_or(|g| g == c.game)
                && c.size_mb >= q.min_size_mb
                && (q.text.is_empty() || c.key.contains(&q.text))
        })
        .collect()
}

/// A permutation of all ids sorted by `key` (newest/largest/longest first when `desc`).
#[must_use]
pub fn sorted_order(clips: &[Clip], key: SortKey, desc: bool) -> Vec<u32> {
    let mut v: Vec<u32> = (0..clips.len() as u32).collect();
    match key {
        SortKey::Name => {
            v.sort_unstable_by(|&a, &b| clips[a as usize].name.cmp(&clips[b as usize].name))
        }
        SortKey::Date => v.sort_unstable_by_key(|&i| clips[i as usize].ts),
        SortKey::Size => v.sort_unstable_by_key(|&i| clips[i as usize].size_mb),
        SortKey::Duration => v.sort_unstable_by_key(|&i| clips[i as usize].dur_s),
    }
    if desc {
        v.reverse();
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generation_is_deterministic_and_plausible() {
        let a = generate(1000, 7);
        let b = generate(1000, 7);
        assert_eq!(a.len(), 1000);
        assert!(
            a.iter()
                .zip(&b)
                .all(|(x, y)| x.name == y.name && x.size_mb == y.size_mb && x.ts == y.ts)
        );
        assert!(
            a.iter()
                .all(|c| c.dur_s >= 15 && c.size_mb > 0 && (c.game as usize) < GAMES.len())
        );
        assert_ne!(generate(10, 8)[3].name, generate(10, 7)[3].name);
    }

    #[test]
    fn civil_dates() {
        assert_eq!(civil(0), (2020, 1, 1));
        assert_eq!(civil(59), (2020, 2, 29)); // leap year
        assert_eq!(civil(366), (2021, 1, 1));
        assert_eq!(date_text(86_400 + 3_723), "2020-01-02 01:02:03");
    }

    #[test]
    fn sort_filter_and_search() {
        let clips = generate(2000, 3);
        let by_size = sorted_order(&clips, SortKey::Size, true);
        assert!(
            by_size
                .windows(2)
                .all(|w| clips[w[0] as usize].size_mb >= clips[w[1] as usize].size_mb)
        );
        let by_name = sorted_order(&clips, SortKey::Name, false);
        assert!(
            by_name
                .windows(2)
                .all(|w| clips[w[0] as usize].name <= clips[w[1] as usize].name)
        );
        let q = Query {
            text: "titan".into(),
            game: None,
            min_size_mb: 0,
        };
        let hits = filter(&clips, &by_name, &q);
        assert!(
            !hits.is_empty()
                && hits
                    .iter()
                    .all(|&i| clips[i as usize].key.contains("titan"))
        );
        let g = Query {
            game: Some(0),
            ..Query::default()
        };
        assert!(
            filter(&clips, &by_name, &g)
                .iter()
                .all(|&i| clips[i as usize].game == 0)
        );
    }
}
