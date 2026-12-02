//! Deterministic synthetic library records for scalability tests: the rows are really written to SQLite (same schema, same indexes, same
//! write path as scanned clips) but no media files exist for them. Representative spread of sizes, durations, dates, codecs, games, states.

use crate::db::{Library, Result, new_uid};
use crate::paths;
use rusqlite::params;

/// What to generate.
#[derive(Debug, Clone)]
pub struct SynthSpec {
    /// Clips.
    pub clips: usize,
    /// Folders the clips are spread over.
    pub folders: usize,
    /// Distinct games.
    pub games: usize,
    /// Percentage of clips without game information.
    pub no_game_pct: u64,
    /// Seed (same seed → identical data).
    pub seed: u64,
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

const GAME_NAMES: &[&str] = &[
    "Aurora Trials",
    "Brickfall",
    "Cinder Arena",
    "Deep Orbit",
    "Echo Valley",
    "Frostline",
    "Gearhaven",
    "Hollow Peak",
    "Ironveil",
    "Jade Circuit",
    "Kestrel Run",
    "Lumen Keep",
    "Moss & Ember",
    "Nova Drift",
    "Obsidian Court",
    "Pixel Harbor",
    "Quartz Rush",
    "Rift Garden",
    "Skyforge",
    "Tidal Arc",
    "Umbra",
    "Vector Grove",
    "Wild Meridian",
    "Zenith Yard",
];

/// Fills an (empty) library with `spec.clips` clips. Folder paths are `root\synthetic-N` (they need not exist).
///
/// # Errors
/// SQLite errors.
pub fn fill_synthetic(lib: &mut Library, spec: &SynthSpec, root: &str) -> Result<()> {
    let mut rng = Rng(spec.seed | 1);
    let now = paths::now_ms();
    let tx = lib.immediate_tx()?;
    let mut folder_ids = Vec::new();
    for k in 0..spec.folders.max(1) {
        let path = format!("{root}\\synthetic-{k}");
        tx.execute(
            "INSERT INTO folders(uid, path, path_key, display_name, recursive, availability, added_ms) VALUES(?1,?2,?3,?4,1,1,?5)",
            params![new_uid(), path, paths::path_key(&path), format!("Synthetic {k}"), now],
        )?;
        folder_ids.push((tx.last_insert_rowid(), path));
    }
    {
        let mut ins = tx.prepare(
            "INSERT INTO clips(uid, path, path_key, file_name, name_key, folder_id, size_bytes, created_ms, modified_ms, recorded_ms, sort_date_ms,
               duration_ms, container, video_codec, width, height, fps_milli, audio_tracks, game, game_source, meta_state, meta_error, availability,
               seen_gen, first_seen_ms, last_seen_ms, identity)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,1,?24,?24,?25) RETURNING id",
        )?;
        let mut mem = tx.prepare("INSERT INTO clip_folders(folder_id, clip_id) VALUES(?1, ?2)")?;
        let two_years_ms: u64 = 2 * 365 * 86_400_000;
        let games = spec.games.clamp(1, GAME_NAMES.len());
        for i in 0..spec.clips {
            let (fid, fpath) = &folder_ids[rng.below(folder_ids.len() as u64) as usize];
            let game_idx = rng.below(games as u64) as usize;
            let game =
                (rng.below(100) >= spec.no_game_pct).then(|| GAME_NAMES[game_idx].to_string());
            let tag = game
                .as_deref()
                .map_or("clip", |g| g.split(' ').next().unwrap_or("clip"));
            // a few names with non-ASCII characters
            let name = match i % 97 {
                0 => format!("{tag}_zażółć_gęślą_{i:06}.mp4"),
                1 => format!("{tag}_試合_{i:06}.mkv"),
                _ => format!(
                    "{tag}_{i:06}.{}",
                    ["mp4", "mp4", "mp4", "mkv", "webm"][rng.below(5) as usize]
                ),
            };
            let path = format!("{fpath}\\{name}");
            let modified = now - i64::try_from(rng.below(two_years_ms)).unwrap_or(0);
            let recorded = (rng.below(10) < 7)
                .then_some(modified - i64::try_from(rng.below(3_600_000)).unwrap_or(0));
            let size = 5_000_000 + i64::try_from(rng.below(2_000_000_000)).unwrap_or(0);
            let (w, h) = [
                (1920, 1080),
                (1920, 1080),
                (2560, 1440),
                (1280, 720),
                (3840, 2160),
            ][rng.below(5) as usize];
            let state = match rng.below(100) {
                0..=93 => 1,
                94..=96 => 2,
                97 => 3,
                _ => 4,
            };
            let complete = state == 1;
            let container = if name.ends_with("mkv") {
                "matroska"
            } else if name.ends_with("webm") {
                "webm"
            } else {
                "mp4"
            };
            let codec = ["h264", "h264", "h264", "h264", "hevc", "av1"][rng.below(6) as usize];
            let uid = new_uid();
            let identity = format!("syn-{uid}");
            let id: i64 = ins.query_row(
                params![
                    uid,
                    path,
                    paths::path_key(&path),
                    name,
                    name.to_lowercase(),
                    fid,
                    size,
                    modified - 1000,
                    modified,
                    recorded,
                    recorded.unwrap_or(modified),
                    complete.then(|| 5_000 + i64::try_from(rng.below(600_000)).unwrap_or(0)),
                    complete.then_some(container),
                    complete.then_some(codec),
                    complete.then_some(w),
                    complete.then_some(h),
                    complete
                        .then(|| [30_000, 60_000, 60_000, 59_940, 144_000][rng.below(5) as usize]),
                    complete.then(|| 1 + rng.below(4) as i64),
                    game,
                    game.as_ref().map(|_| "folder"),
                    state,
                    (state == 4).then_some("damaged: synthetic record"),
                    if rng.below(200) == 0 { 2 } else { 1 },
                    1i64.max(now / 1000),
                    identity,
                ],
                |r| r.get(0),
            )?;
            mem.execute(params![fid, id])?;
        }
    }
    tx.commit()?;
    Ok(())
}
