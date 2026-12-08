use std::collections::hash_map::DefaultHasher;
use std::fs::{self, File};
use std::hash::Hasher;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) const SAMPLE_LEN: usize = 8 * 1024;
const SAMPLE_LEN_U64: u64 = 8 * 1024;
pub(crate) const FULL_CHUNK_LEN: usize = 64 * 1024;
#[cfg(target_os = "macos")]
const SF_DATALESS: u32 = 0x4000_0000;
const SEED_LANE_A: [u8; 16] = *b"sektor-dup-laneA";
const SEED_LANE_B: [u8; 16] = *b"sektor-dup-laneB";

pub(crate) type Digest128 = [u64; 2];
pub(crate) type FileIdentity = (u64, u64);

pub(crate) fn sample_digest(
    path: &Path,
    expected_size: u64,
    buf: &mut [u8],
) -> Option<(Digest128, Option<FileIdentity>)> {
    let (mut file, file_id) = open_regular_file(path, expected_size)?;
    let mut hasher = DualHasher::new();
    let head_len = usize::try_from(expected_size.min(SAMPLE_LEN_U64)).unwrap_or(SAMPLE_LEN);
    if head_len > 0 {
        file.read_exact(&mut buf[..head_len]).ok()?;
        hasher.update(&buf[..head_len]);
    }
    if expected_size > SAMPLE_LEN_U64 {
        let tail_start = expected_size
            .saturating_sub(SAMPLE_LEN_U64)
            .max(SAMPLE_LEN_U64);
        if tail_start > SAMPLE_LEN_U64 {
            file.seek(SeekFrom::Start(tail_start)).ok()?;
        }
        let tail_len = usize::try_from(expected_size - tail_start).unwrap_or(SAMPLE_LEN);
        file.read_exact(&mut buf[..tail_len]).ok()?;
        hasher.update(&buf[..tail_len]);
    }
    Some((hasher.finish(), file_id))
}

pub(crate) fn full_digest(
    path: &Path,
    expected_size: u64,
    buf: &mut [u8],
    cancel: &AtomicBool,
) -> Option<Digest128> {
    let (mut file, _) = open_regular_file(path, expected_size)?;
    let mut hasher = DualHasher::new();
    let mut total = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let read_len = match file.read(buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
        hasher.update(&buf[..read_len]);
        total = total.saturating_add(u64::try_from(read_len).unwrap_or(u64::MAX));
        if total > expected_size {
            return None;
        }
    }
    (total == expected_size).then(|| hasher.finish())
}

pub(crate) fn files_equal(
    path_a: &Path,
    path_b: &Path,
    expected_size: u64,
    buf_a: &mut [u8],
    buf_b: &mut [u8],
    cancel: &AtomicBool,
) -> bool {
    let (Some((mut fa, id_a)), Some((mut fb, id_b))) = (
        open_regular_file(path_a, expected_size),
        open_regular_file(path_b, expected_size),
    ) else {
        return false;
    };
    if id_a.is_some() && id_a == id_b {
        return false;
    }
    let chunk_cap = u64::try_from(buf_a.len().min(buf_b.len())).unwrap_or(u64::MAX);
    let mut remaining = expected_size;
    while remaining > 0 {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        let to_read = usize::try_from(remaining.min(chunk_cap)).unwrap_or(FULL_CHUNK_LEN);
        if fa.read_exact(&mut buf_a[..to_read]).is_err()
            || fb.read_exact(&mut buf_b[..to_read]).is_err()
        {
            return false;
        }
        if buf_a[..to_read] != buf_b[..to_read] {
            return false;
        }
        remaining = remaining.saturating_sub(u64::try_from(to_read).unwrap_or(0));
    }
    at_eof(&mut fa) && at_eof(&mut fb)
}

fn open_regular_file(path: &Path, expected_size: u64) -> Option<(File, Option<FileIdentity>)> {
    let lmeta = fs::symlink_metadata(path).ok()?;
    if !lmeta.is_file() || lmeta.len() != expected_size {
        return None;
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt as _;
        if (lmeta.st_flags() & SF_DATALESS) != 0 {
            return None;
        }
    }
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() != expected_size {
        return None;
    }
    #[cfg(unix)]
    let file_id = {
        use std::os::unix::fs::MetadataExt as _;
        if meta.dev() != lmeta.dev() || meta.ino() != lmeta.ino() {
            return None;
        }
        (meta.ino() != 0).then(|| (meta.dev(), meta.ino()))
    };
    #[cfg(not(unix))]
    let file_id = None;
    Some((file, file_id))
}

fn at_eof(file: &mut File) -> bool {
    let mut extra = [0u8; 1];
    loop {
        match file.read(&mut extra) {
            Ok(0) => return true,
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            Ok(_) | Err(_) => return false,
        }
    }
}

struct DualHasher {
    lane_a: DefaultHasher,
    lane_b: DefaultHasher,
}

impl DualHasher {
    fn new() -> Self {
        let mut lane_a = DefaultHasher::new();
        let mut lane_b = DefaultHasher::new();
        lane_a.write(&SEED_LANE_A);
        lane_b.write(&SEED_LANE_B);
        Self { lane_a, lane_b }
    }

    fn update(&mut self, bytes: &[u8]) {
        self.lane_a.write(bytes);
        self.lane_b.write(bytes);
    }

    fn finish(self) -> Digest128 {
        [self.lane_a.finish(), self.lane_b.finish()]
    }
}
