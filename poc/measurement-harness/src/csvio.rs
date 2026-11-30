//! Sample record and its CSV representation (safe code). Unavailable metrics are written as `NA`, never as `0`.

use std::collections::HashMap;
use std::io::BufRead;

/// Names of the numeric metric columns, in CSV order (after the fixed identity columns).
pub const NMETRICS: usize = 23;

/// Names of the numeric metric columns, in CSV order (after the fixed identity columns).
pub const METRICS: [&str; NMETRICS] = [
    "private_bytes",
    "working_set",
    "peak_working_set",
    "cpu_time_ms",
    "cpu_pct_total",
    "cpu_pct_core",
    "handles",
    "threads",
    "io_read_ops",
    "io_write_ops",
    "io_read_bytes",
    "io_write_bytes",
    "disk_free_bytes",
    "tree_procs",
    "tree_private_bytes",
    "tree_working_set",
    "tree_handles",
    "tree_threads",
    "tree_cpu_time_ms",
    "sample_cost_us",
    "interval_error_ms",
    "threads_t_ms",
    "threads_cost_us",
];

/// Index constants into [`Sample::v`].
pub mod idx {
    /// `private_bytes`
    pub const PRIVATE: usize = 0;
    /// `working_set`
    pub const WORKING_SET: usize = 1;
    /// `peak_working_set`
    pub const PEAK_WS: usize = 2;
    /// `cpu_time_ms`
    pub const CPU_TIME: usize = 3;
    /// `cpu_pct_total` (normalised by logical CPUs)
    pub const CPU_PCT_TOTAL: usize = 4;
    /// `cpu_pct_core` (100 = one logical CPU fully busy)
    pub const CPU_PCT_CORE: usize = 5;
    /// `handles`
    pub const HANDLES: usize = 6;
    /// `threads`
    pub const THREADS: usize = 7;
    /// `io_read_ops`
    pub const IO_READ_OPS: usize = 8;
    /// `io_write_ops`
    pub const IO_WRITE_OPS: usize = 9;
    /// `io_read_bytes`
    pub const IO_READ_BYTES: usize = 10;
    /// `io_write_bytes`
    pub const IO_WRITE_BYTES: usize = 11;
    /// `disk_free_bytes`
    pub const DISK_FREE: usize = 12;
    /// `tree_procs`
    pub const TREE_PROCS: usize = 13;
    /// `tree_private_bytes`
    pub const TREE_PRIVATE: usize = 14;
    /// `tree_working_set`
    pub const TREE_WS: usize = 15;
    /// `tree_handles`
    pub const TREE_HANDLES: usize = 16;
    /// `tree_threads`
    pub const TREE_THREADS: usize = 17;
    /// `tree_cpu_time_ms`
    pub const TREE_CPU: usize = 18;
    /// `sample_cost_us`
    pub const COST_US: usize = 19;
    /// `interval_error_ms`
    pub const INTERVAL_ERR: usize = 20;
    /// `threads_t_ms`: monotonic time (ms since run start) at which the thread count was ACTUALLY read;
    /// `NA` when this tick did not read it (values are never carried forward).
    pub const THREADS_T: usize = 21;
    /// `threads_cost_us`: wall cost of that read.
    pub const THREADS_COST: usize = 22;
}

/// One measurement of the monitored process (and, optionally, its job-object tree).
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    /// Sequence number starting at 0.
    pub seq: u64,
    /// Milliseconds since the start of the run, from the monotonic clock.
    pub t_mono_ms: f64,
    /// Wall-clock time (Unix epoch, ms) — informational only; never used for deltas.
    pub wall_unix_ms: u64,
    /// Monitored process id.
    pub pid: u32,
    /// Process creation time (FILETIME ticks): together with `pid` this is the process identity (PID reuse guard).
    pub proc_start_ft: u64,
    /// Metric values in [`METRICS`] order; `None` = unavailable.
    pub v: [Option<f64>; NMETRICS],
}

/// CSV header line (without newline).
pub fn header() -> String {
    let mut h = String::from("seq,t_mono_ms,wall_unix_ms,pid,proc_start_ft");
    for m in METRICS {
        h.push(',');
        h.push_str(m);
    }
    h
}

fn fmt_opt(v: Option<f64>) -> String {
    match v {
        Some(x) if x.is_finite() => {
            if x.fract() == 0.0 && x.abs() < 9.0e15 {
                format!("{}", x as i64)
            } else {
                format!("{x:.3}")
            }
        }
        _ => "NA".to_string(),
    }
}

impl Sample {
    /// Creates a sample with all metrics unavailable.
    pub fn empty(
        seq: u64,
        t_mono_ms: f64,
        wall_unix_ms: u64,
        pid: u32,
        proc_start_ft: u64,
    ) -> Self {
        Self {
            seq,
            t_mono_ms,
            wall_unix_ms,
            pid,
            proc_start_ft,
            v: [None; NMETRICS],
        }
    }

    /// Serialises the sample as one CSV row (without newline).
    pub fn to_row(&self) -> String {
        let mut s = format!(
            "{},{:.3},{},{},{}",
            self.seq, self.t_mono_ms, self.wall_unix_ms, self.pid, self.proc_start_ft
        );
        for v in self.v {
            s.push(',');
            s.push_str(&fmt_opt(v));
        }
        s
    }
}

/// Errors while reading a samples file.
#[derive(Debug)]
pub enum CsvError {
    /// I/O error.
    Io(std::io::Error),
    /// The header is missing or lacks mandatory columns.
    BadHeader(String),
}

impl std::fmt::Display for CsvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CsvError::Io(e) => write!(f, "I/O error: {e}"),
            CsvError::BadHeader(s) => write!(f, "bad samples header: {s}"),
        }
    }
}

impl std::error::Error for CsvError {}

impl From<std::io::Error> for CsvError {
    fn from(e: std::io::Error) -> Self {
        CsvError::Io(e)
    }
}

/// Outcome of a streaming read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReadStats {
    /// Rows passed to the callback.
    pub rows: u64,
    /// Malformed rows skipped.
    pub skipped: u64,
    /// Valid rows beyond `max_rows` that were NOT delivered (input larger than the analysis limit).
    pub over_limit: u64,
}

/// Streams a `samples.csv`, calling `f` for each valid row. Memory use does not depend on the file size.
/// Malformed rows are counted and skipped; rows beyond `max_rows` are counted, not delivered.
pub fn for_each_sample(
    reader: impl BufRead,
    max_rows: u64,
    mut f: impl FnMut(&Sample),
) -> Result<ReadStats, CsvError> {
    let mut lines = reader.lines();
    let head = lines
        .next()
        .ok_or_else(|| CsvError::BadHeader("empty file".into()))??;
    let cols: Vec<&str> = head.split(',').collect();
    let pos: HashMap<&str, usize> = cols.iter().enumerate().map(|(i, c)| (*c, i)).collect();
    for need in ["seq", "t_mono_ms", "pid"] {
        if !pos.contains_key(need) {
            return Err(CsvError::BadHeader(format!("missing column {need}")));
        }
    }
    let mut st = ReadStats::default();
    for line in lines {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        match parse_row(&line, &pos, cols.len()) {
            Some(_) if st.rows >= max_rows => st.over_limit += 1,
            Some(s) => {
                st.rows += 1;
                f(&s);
            }
            None => st.skipped += 1,
        }
    }
    Ok(st)
}

fn parse_row(line: &str, pos: &HashMap<&str, usize>, ncols: usize) -> Option<Sample> {
    let f: Vec<&str> = line.split(',').collect();
    // A row must have exactly as many fields as the header: a truncated row is damaged, not a row with NA metrics.
    if f.len() != ncols {
        return None;
    }
    let get = |name: &str| pos.get(name).and_then(|&i| f.get(i)).copied();
    let seq = get("seq")?.parse::<u64>().ok()?;
    let t = get("t_mono_ms")?.parse::<f64>().ok()?;
    if !t.is_finite() {
        return None;
    }
    let pid = get("pid")?.parse::<u32>().ok()?;
    let wall = get("wall_unix_ms")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let start = get("proc_start_ft")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let mut s = Sample::empty(seq, t, wall, pid, start);
    for (i, m) in METRICS.iter().enumerate() {
        s.v[i] = get(m).and_then(|x| {
            if x == "NA" {
                None
            } else {
                x.parse::<f64>().ok()
            }
        });
    }
    Some(s)
}

/// Reads a `samples.csv` produced by this tool. Malformed rows are counted and skipped, not fatal.
/// At most `max_rows` rows are kept (bounded memory); the number of skipped/ignored rows is returned.
pub fn read_samples(
    reader: impl BufRead,
    max_rows: usize,
) -> Result<(Vec<Sample>, usize), CsvError> {
    let mut lines = reader.lines();
    let head = lines
        .next()
        .ok_or_else(|| CsvError::BadHeader("empty file".into()))??;
    let cols: Vec<&str> = head.split(',').collect();
    let pos: HashMap<&str, usize> = cols.iter().enumerate().map(|(i, c)| (*c, i)).collect();
    for need in ["seq", "t_mono_ms", "pid"] {
        if !pos.contains_key(need) {
            return Err(CsvError::BadHeader(format!("missing column {need}")));
        }
    }
    let mut out = Vec::new();
    let mut skipped = 0usize;
    for line in lines {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split(',').collect();
        let get = |name: &str| pos.get(name).and_then(|&i| f.get(i)).copied();
        let parsed = (|| {
            let seq = get("seq")?.parse::<u64>().ok()?;
            let t = get("t_mono_ms")?.parse::<f64>().ok()?;
            let pid = get("pid")?.parse::<u32>().ok()?;
            let wall = get("wall_unix_ms")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let start = get("proc_start_ft")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let mut s = Sample::empty(seq, t, wall, pid, start);
            for (i, m) in METRICS.iter().enumerate() {
                s.v[i] = get(m).and_then(|x| {
                    if x == "NA" {
                        None
                    } else {
                        x.parse::<f64>().ok()
                    }
                });
            }
            Some(s)
        })();
        match parsed {
            Some(s) if out.len() < max_rows => out.push(s),
            Some(_) => skipped += 1,
            None => skipped += 1,
        }
    }
    Ok((out, skipped))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_matches_row_arity() {
        let s = Sample::empty(0, 1.5, 123, 42, 7);
        assert_eq!(header().split(',').count(), s.to_row().split(',').count());
    }

    #[test]
    fn na_is_preserved_and_never_zero() {
        let mut s = Sample::empty(3, 1000.0, 5, 10, 11);
        s.v[idx::PRIVATE] = Some(1048576.0);
        s.v[idx::CPU_PCT_TOTAL] = Some(0.0);
        let text = format!("{}\n{}\n", header(), s.to_row());
        let (rows, skipped) = read_samples(text.as_bytes(), 10).unwrap();
        assert_eq!(skipped, 0);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].v[idx::PRIVATE], Some(1048576.0));
        assert_eq!(
            rows[0].v[idx::CPU_PCT_TOTAL],
            Some(0.0),
            "a real zero must stay zero"
        );
        assert_eq!(
            rows[0].v[idx::HANDLES],
            None,
            "unavailable must stay unavailable"
        );
    }

    #[test]
    fn malformed_rows_are_skipped_and_counted_and_rows_are_bounded() {
        let s = Sample::empty(1, 1.0, 1, 1, 1);
        let text = format!(
            "{}\n{}\nnot,a,row\n{}\n{}\n",
            header(),
            s.to_row(),
            s.to_row(),
            s.to_row()
        );
        let (rows, skipped) = read_samples(text.as_bytes(), 2).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(skipped, 2, "one malformed + one over the row bound");
    }

    #[test]
    fn bad_header_is_an_error() {
        assert!(read_samples("a,b,c\n1,2,3\n".as_bytes(), 10).is_err());
        assert!(read_samples("".as_bytes(), 10).is_err());
    }
}
