//! On-disk segment ring written by `blaze-capture` and read by the daemon.
//!
//! Contract with the capture helper:
//! * It writes closed-GOP MPEG-TS segments named `seg_<seq:010>.ts`, each starting
//!   on a keyframe and `seg_secs` long, into `dir` (normally under `/dev/shm`).
//! * A segment is written as `seg_<seq>.ts.part` and renamed once complete,
//!   so every `.ts` file seen here is finished.
//! * Sequence numbers only grow; a gap means the encoder restarted.
//! Because each segment starts on a keyframe, saving a clip is a byte-wise
//! concatenation (no re-encode), later remuxed to MP4 with `ffmpeg -c copy`.

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub seq: u64,
    pub path: PathBuf,
    pub len: u64,
}

pub struct Ring {
    pub dir: PathBuf,
    pub seg_secs: u32,
}

fn parse_seq(name: &str) -> Option<u64> {
    let digits = name.strip_prefix("seg_")?.strip_suffix(".ts")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None; // rejects "+5", "-1", " 5"
    }
    digits.parse().ok()
}

/// Create (or validate) the ring directory: owned by us, mode 0700, not a symlink.
/// Screen footage must never be readable by other local users.
pub fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent)?;
    }
    match fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let md = fs::symlink_metadata(dir)?; // does not follow symlinks
    let me = fs::metadata("/proc/self")?.uid();
    if !md.is_dir() || md.uid() != me || md.permissions().mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} must be a real directory owned by you with mode 0700", dir.display()),
        ));
    }
    Ok(())
}

impl Ring {
    pub fn new(dir: impl Into<PathBuf>, seg_secs: u32) -> Ring {
        Ring { dir: dir.into(), seg_secs: seg_secs.max(1) }
    }

    /// Completed segments, oldest first.
    pub fn list(&self) -> Vec<Segment> {
        let Ok(rd) = fs::read_dir(&self.dir) else { return Vec::new() };
        let mut v: Vec<Segment> = rd
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                if !e.file_type().ok()?.is_file() {
                    return None; // symlinks, dirs, sockets are never segments
                }
                let name = e.file_name().to_string_lossy().into_owned();
                let seq = parse_seq(&name)?;
                Some(Segment { seq, len: e.metadata().ok()?.len(), path: e.path() })
            })
            .collect();
        v.sort_by_key(|s| s.seq);
        v
    }

    /// Newest contiguous run covering at least `secs` (or as much as exists).
    pub fn last_secs(&self, secs: u32) -> Vec<Segment> {
        let want = secs.div_ceil(self.seg_secs).max(1) as usize;
        let all = self.list();
        let mut run: Vec<Segment> = Vec::new();
        for s in all.into_iter().rev() {
            if let Some(prev) = run.last() {
                if prev.seq != s.seq + 1 {
                    break; // encoder restarted: older data is not contiguous
                }
            }
            run.push(s);
            if run.len() == want {
                break;
            }
        }
        run.reverse();
        run
    }

    /// Delete everything older than the newest `keep_secs` worth of segments
    /// (and stale partial files). Returns how many files were removed.
    pub fn prune(&self, keep_secs: u32) -> usize {
        let keep = keep_secs.div_ceil(self.seg_secs) as usize + 1;
        let all = self.list();
        let mut removed = 0;
        if let (Some(newest), Ok(rd)) = (all.last().map(|s| s.seq), fs::read_dir(&self.dir)) {
            for e in rd.filter_map(|e| e.ok()) {
                let name = e.file_name().to_string_lossy().into_owned();
                let stale = name
                    .strip_suffix(".ts.part")
                    .and_then(|n| n.strip_prefix("seg_"))
                    .and_then(|d| d.parse::<u64>().ok())
                    .is_some_and(|q| q <= newest);
                if stale && fs::remove_file(e.path()).is_ok() {
                    removed += 1;
                }
            }
        }
        if all.len() > keep {
            for s in &all[..all.len() - keep] {
                if fs::remove_file(&s.path).is_ok() {
                    removed += 1;
                }
            }
        }
        removed
    }

    pub fn total_bytes(&self) -> u64 {
        self.list().iter().map(|s| s.len).sum()
    }
}

/// Byte-concatenate segments into one TS file (mode 0600, never follows symlinks).
/// All inputs are opened first so a concurrent prune cannot remove one mid-save.
pub fn concat(segs: &[Segment], out: &Path) -> io::Result<u64> {
    if segs.is_empty() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "replay buffer is empty"));
    }
    let mut files = Vec::with_capacity(segs.len());
    for s in segs {
        files.push(
            fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(&s.path)?,
        );
    }
    let tmp = out.with_extension("ts.part");
    let _ = fs::remove_file(&tmp); // a stale (or planted) part file must not be reused
    let res = (|| {
        let f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&tmp)?;
        let mut w = io::BufWriter::new(f);
        let mut total = 0;
        for mut f in files {
            total += io::copy(&mut f, &mut w)?;
        }
        w.flush()?;
        drop(w);
        fs::rename(&tmp, out)?;
        Ok(total)
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("bm-ring-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }
    fn seg(d: &Path, seq: u64, body: &str) {
        fs::write(d.join(format!("seg_{seq:010}.ts")), body).unwrap();
    }

    #[test]
    fn picks_newest_window_and_ignores_partials() {
        let d = tmp("a");
        for i in 1..=10 {
            seg(&d, i, &i.to_string());
        }
        fs::write(d.join("seg_0000000011.ts.part"), "x").unwrap();
        let r = Ring::new(&d, 2);
        let got = r.last_secs(6); // 3 segments
        assert_eq!(got.iter().map(|s| s.seq).collect::<Vec<_>>(), vec![8, 9, 10]);
        // asking for more than exists returns all
        assert_eq!(r.last_secs(1000).len(), 10);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn stops_at_gap_after_encoder_restart() {
        let d = tmp("b");
        for i in [1, 2, 3, 7, 8] {
            seg(&d, i, "x");
        }
        let got = Ring::new(&d, 2).last_secs(60);
        assert_eq!(got.iter().map(|s| s.seq).collect::<Vec<_>>(), vec![7, 8]);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn prune_keeps_window_plus_one() {
        let d = tmp("c");
        for i in 1..=20 {
            seg(&d, i, "x");
        }
        let r = Ring::new(&d, 2);
        assert_eq!(r.prune(10), 14); // keep 5+1 of 20
        assert_eq!(r.list().first().unwrap().seq, 15);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn concat_is_bytewise_and_empty_errors() {
        let d = tmp("d");
        seg(&d, 1, "AA");
        seg(&d, 2, "BB");
        let r = Ring::new(&d, 2);
        let out = d.join("clip.ts");
        assert_eq!(concat(&r.list(), &out).unwrap(), 4);
        assert_eq!(fs::read_to_string(&out).unwrap(), "AABB");
        assert!(concat(&[], &d.join("none.ts")).is_err());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn private_dir_rules_and_symlink_segments_ignored() {
        use std::os::unix::fs::symlink;
        let d = tmp("e");
        let ring = d.join("ring");
        ensure_private_dir(&ring).unwrap();
        assert_eq!(fs::metadata(&ring).unwrap().permissions().mode() & 0o777, 0o700);
        // loosened permissions are refused
        fs::set_permissions(&ring, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(ensure_private_dir(&ring).is_err());
        fs::set_permissions(&ring, fs::Permissions::from_mode(0o700)).unwrap();
        // a symlinked dir is refused
        let link = d.join("link");
        symlink(&ring, &link).unwrap();
        assert!(ensure_private_dir(&link).is_err());
        // a symlink posing as a segment is ignored and never followed
        fs::write(d.join("secret"), "TOP-SECRET").unwrap();
        symlink(d.join("secret"), ring.join("seg_0000000009.ts")).unwrap();
        seg(&ring, 10, "ok");
        let r = Ring::new(&ring, 2);
        assert_eq!(r.list().iter().map(|s| s.seq).collect::<Vec<_>>(), vec![10]);
        // clips are 0600
        let out = ring.join("clip.ts");
        concat(&r.list(), &out).unwrap();
        assert_eq!(fs::metadata(&out).unwrap().permissions().mode() & 0o777, 0o600);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn rejects_odd_sequence_names_and_prunes_stale_parts() {
        assert_eq!(parse_seq("seg_0000000005.ts"), Some(5));
        assert_eq!(parse_seq("seg_+5.ts"), None);
        assert_eq!(parse_seq("seg_.ts"), None);
        let d = tmp("f");
        for i in 1..=4 {
            seg(&d, i, "x");
        }
        fs::write(d.join("seg_0000000002.ts.part"), "x").unwrap(); // stale
        fs::write(d.join("seg_0000000005.ts.part"), "x").unwrap(); // in progress
        Ring::new(&d, 2).prune(100);
        assert!(!d.join("seg_0000000002.ts.part").exists());
        assert!(d.join("seg_0000000005.ts.part").exists());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn concat_cleans_part_on_error_and_ignores_planted_part_symlink() {
        use std::os::unix::fs::symlink;
        let d = tmp("g");
        seg(&d, 1, "AA");
        let victim = d.join("victim");
        fs::write(&victim, "KEEP").unwrap();
        symlink(&victim, d.join("clip.ts.part")).unwrap();
        let r = Ring::new(&d, 2);
        concat(&r.list(), &d.join("clip.ts")).unwrap();
        assert_eq!(fs::read_to_string(&victim).unwrap(), "KEEP");
        // vanished input -> error and no .part left behind
        let bad = Segment { seq: 99, path: d.join("gone.ts"), len: 0 };
        assert!(concat(&[bad], &d.join("x.ts")).is_err());
        assert!(!d.join("x.ts.part").exists());
        let _ = fs::remove_dir_all(&d);
    }
}
