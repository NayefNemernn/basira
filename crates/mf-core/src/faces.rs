//! Face fingerprints kept in memory. Once organised, similar faces sit together in groups, and a
//! search reads only the groups closest to the face it looks for.

use std::io::{self, Read, Write};
use std::path::Path;

pub const DIM: usize = 128;

/// SFace's published score above which two faces are the same person.
pub const SAME_PERSON: f32 = 0.363;

/// Share of the groups a search reads: 1 in 16.
const PROBE_SHARE: usize = 16;

/// The most threads a search uses, whatever it is asked for.
const MAX_THREADS: usize = 16;

const MAGIC: &[u8; 8] = b"MFFACES1";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceHit {
    pub face: u32,
    /// Cosine similarity, -1.0 to 1.0.
    pub score: f32,
}

#[derive(Default)]
pub struct FaceIndex {
    /// `DIM` bytes per face, one after the other: first the organised groups, then faces added later.
    data: Vec<i8>,
    /// The id of each stored face, in the same order as `data`.
    ids: Vec<u32>,
    /// One packed fingerprint per group: the average of its faces.
    centres: Vec<i8>,
    /// Where each group starts in `ids`, plus where the last one ends.
    starts: Vec<usize>,
}

/// Scales to length 1 and stores each number in one byte. `None` if there is nothing to compare.
pub fn pack(v: &[f32; DIM]) -> Option<[i8; DIM]> {
    let len = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if !len.is_finite() || len < 1e-6 {
        return None;
    }
    Some(v.map(|x| (x / len * 127.0).round() as i8))
}

fn dot(a: &[i8], b: &[i8]) -> i32 {
    a.iter().zip(b).map(|(x, y)| (*x as i16 * *y as i16) as i32).sum()
}

/// Best first; equal scores put the lower id first so results never jump around.
fn order(a: &(i32, u32), b: &(i32, u32)) -> std::cmp::Ordering {
    b.0.cmp(&a.0).then(a.1.cmp(&b.1))
}

fn best_in(faces: &[i8], ids: &[u32], q: &[i8; DIM], k: usize, best: &mut Vec<(i32, u32)>) {
    for (face, id) in faces.chunks_exact(DIM).zip(ids) {
        let hit = (dot(face, q), *id);
        if best.len() == k && order(&hit, &best[k - 1]).is_ge() {
            continue;
        }
        let at = best.partition_point(|b| order(b, &hit).is_lt());
        best.insert(at, hit);
        best.truncate(k);
    }
}

/// The group whose centre is closest to `face`.
fn nearest(centres: &[i8], face: &[i8]) -> usize {
    let mut best = (i32::MIN, 0);
    for (g, c) in centres.chunks_exact(DIM).enumerate() {
        best = best.max((dot(c, face), usize::MAX - g));
    }
    usize::MAX - best.1
}

/// Runs `work` on up to `threads` equal parts of `0..n` and returns the results in order.
fn in_parts<T: Send>(n: usize, threads: usize, work: impl Fn(std::ops::Range<usize>) -> T + Sync) -> Vec<T> {
    let threads = threads.clamp(1, MAX_THREADS).min(n.max(1));
    let size = n.div_ceil(threads).max(1);
    std::thread::scope(|s| {
        let parts: Vec<_> = (0..n)
            .step_by(size)
            .map(|from| {
                let work = &work;
                s.spawn(move || work(from..(from + size).min(n)))
            })
            .collect();
        parts.into_iter().map(|p| p.join().expect("face thread")).collect()
    })
}

fn bad(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("The face index file is damaged: {why}"))
}

impl FaceIndex {
    pub fn with_capacity(n: usize) -> FaceIndex {
        FaceIndex { data: Vec::with_capacity(n * DIM), ids: Vec::with_capacity(n), ..Default::default() }
    }

    /// Returns the new face's id, or `None` if the fingerprint is empty or broken.
    /// Faces added after `organise` are always read by searches until it runs again.
    pub fn push(&mut self, v: &[f32; DIM]) -> Option<u32> {
        let id = self.len() as u32;
        self.data.extend_from_slice(&pack(v)?);
        self.ids.push(id);
        Some(id)
    }

    fn organised(&self) -> usize {
        self.starts.last().copied().unwrap_or(0)
    }

    /// Sorts all faces into about `groups` groups of similar faces. Takes a while: meant for
    /// a background thread after a scan.
    pub fn organise(&mut self, groups: usize, threads: usize) {
        let n = self.len();
        let groups = groups.clamp(1, n.max(1));
        if n == 0 {
            return;
        }
        // Centres are learned from a sample, then every face goes to its nearest centre.
        let step = (n / (groups * 32)).max(1);
        let sample: Vec<usize> = (0..n).step_by(step).collect();
        let face = |i: usize| &self.data[i * DIM..(i + 1) * DIM];
        let mut centres: Vec<i8> = (0..groups).flat_map(|g| face(sample[g * sample.len() / groups]).to_vec()).collect();
        for _ in 0..6 {
            let nearest_of: Vec<usize> = in_parts(sample.len(), threads, |r| {
                r.map(|s| nearest(&centres, face(sample[s]))).collect::<Vec<_>>()
            })
            .concat();
            let mut sums = vec![0f32; groups * DIM];
            for (s, g) in sample.iter().zip(&nearest_of) {
                for (sum, x) in sums[g * DIM..(g + 1) * DIM].iter_mut().zip(face(*s)) {
                    *sum += *x as f32;
                }
            }
            for (g, sum) in sums.chunks_exact(DIM).enumerate() {
                // A group with no faces keeps its old centre.
                if let Some(c) = pack(sum.try_into().expect("DIM numbers")) {
                    centres[g * DIM..(g + 1) * DIM].copy_from_slice(&c);
                }
            }
        }
        let group_of: Vec<usize> =
            in_parts(n, threads, |r| r.map(|i| nearest(&centres, face(i))).collect::<Vec<_>>()).concat();
        let mut starts = vec![0usize; groups + 1];
        for g in &group_of {
            starts[g + 1] += 1;
        }
        for g in 0..groups {
            starts[g + 1] += starts[g];
        }
        let mut next = starts.clone();
        let (mut data, mut ids) = (vec![0i8; n * DIM], vec![0u32; n]);
        for (i, g) in group_of.iter().enumerate() {
            let at = next[*g];
            next[*g] += 1;
            data[at * DIM..(at + 1) * DIM].copy_from_slice(face(i));
            ids[at] = self.ids[i];
        }
        *self = FaceIndex { data, ids, centres, starts };
    }

    /// The `k` best faces scoring at least `min_score`, best first.
    pub fn search(&self, v: &[f32; DIM], k: usize, threads: usize, min_score: f32) -> Vec<FaceHit> {
        let k = k.min(self.len());
        let Some(q) = pack(v).filter(|_| k > 0) else { return Vec::new() };
        // The rows to read: the closest groups, then everything added since organising.
        let mut rows: Vec<std::ops::Range<usize>> = Vec::new();
        let groups = self.starts.len().saturating_sub(1);
        if groups > 0 {
            let mut by_closeness: Vec<(i32, usize)> =
                self.centres.chunks_exact(DIM).enumerate().map(|(g, c)| (dot(c, &q), g)).collect();
            by_closeness.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            let probe = groups.div_ceil(PROBE_SHARE).max(4).min(groups);
            rows.extend(by_closeness[..probe].iter().map(|(_, g)| self.starts[*g]..self.starts[g + 1]));
        }
        rows.push(self.organised()..self.len());
        // Split the rows into equal parts for the threads.
        let flat: Vec<usize> = rows.iter().flat_map(|r| r.clone()).collect();
        let parts = in_parts(flat.len(), threads, |part| {
            let mut best = Vec::with_capacity(k + 1);
            let mut i = part.start;
            while i < part.end {
                // Read runs of neighbouring rows at once.
                let mut j = i + 1;
                while j < part.end && flat[j] == flat[j - 1] + 1 {
                    j += 1;
                }
                let (a, b) = (flat[i], flat[j - 1] + 1);
                best_in(&self.data[a * DIM..b * DIM], &self.ids[a..b], &q, k, &mut best);
                i = j;
            }
            best
        });
        let mut best: Vec<(i32, u32)> = parts.concat();
        best.sort_unstable_by(order);
        best.truncate(k);
        best.into_iter()
            .map(|(dot, face)| FaceHit { face, score: (dot as f32 / (127.0 * 127.0)).clamp(-1.0, 1.0) })
            .filter(|hit| hit.score >= min_score)
            .collect()
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Memory used by the fingerprints.
    pub fn bytes(&self) -> usize {
        self.data.len() + self.ids.len() * 4 + self.centres.len() + self.starts.len() * 8
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let mut out = io::BufWriter::new(std::fs::File::create(path)?);
        out.write_all(MAGIC)?;
        for n in [self.len(), self.starts.len()] {
            out.write_all(&(n as u64).to_le_bytes())?;
        }
        out.write_all(&self.centres.iter().map(|x| *x as u8).collect::<Vec<_>>())?;
        for s in &self.starts {
            out.write_all(&(*s as u64).to_le_bytes())?;
        }
        for id in &self.ids {
            out.write_all(&id.to_le_bytes())?;
        }
        out.write_all(&self.data.iter().map(|x| *x as u8).collect::<Vec<_>>())?;
        out.flush()
    }

    pub fn load(path: &Path) -> io::Result<FaceIndex> {
        let mut file = io::BufReader::new(std::fs::File::open(path)?);
        let mut take = |n: usize| -> io::Result<Vec<u8>> {
            let mut buf = vec![0u8; n];
            file.read_exact(&mut buf).map_err(|_| bad("it is shorter than it says"))?;
            Ok(buf)
        };
        if take(8)? != MAGIC {
            return Err(bad("wrong kind of file"));
        }
        let mut number = || -> io::Result<u64> { Ok(u64::from_le_bytes(take(8)?.try_into().expect("8 bytes"))) };
        let (n, starts) = (number()? as usize, number()? as usize);
        if n > u32::MAX as usize || starts > n + 1 {
            return Err(bad("impossible sizes"));
        }
        let groups = starts.saturating_sub(1);
        let to_i8 = |v: Vec<u8>| v.into_iter().map(|x| x as i8).collect::<Vec<_>>();
        let centres = to_i8(take(groups * DIM)?);
        let starts: Vec<usize> =
            take(starts * 8)?.chunks_exact(8).map(|b| u64::from_le_bytes(b.try_into().unwrap()) as usize).collect();
        if starts.windows(2).any(|w| w[0] > w[1]) || starts.last().is_some_and(|s| *s > n) {
            return Err(bad("groups out of order"));
        }
        let ids = take(n * 4)?.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
        let data = to_i8(take(n * DIM)?);
        Ok(FaceIndex { data, ids, centres, starts })
    }
}
