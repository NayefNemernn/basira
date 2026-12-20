//! Face fingerprints kept in memory and compared one by one.

pub const DIM: usize = 128;

/// SFace's published score above which two faces are the same person.
pub const SAME_PERSON: f32 = 0.363;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceHit {
    pub face: u32,
    /// Cosine similarity, -1.0 to 1.0.
    pub score: f32,
}

#[derive(Default)]
pub struct FaceIndex {
    /// `DIM` bytes per face, one after the other.
    data: Vec<i8>,
}

/// Scales to length 1 and stores each number in one byte. `None` if there is nothing to compare.
fn pack(v: &[f32; DIM]) -> Option<[i8; DIM]> {
    let len = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if !len.is_finite() || len < 1e-6 {
        return None;
    }
    Some(v.map(|x| (x / len * 127.0).round() as i8))
}

fn dot(a: &[i8], b: &[i8; DIM]) -> i32 {
    a.iter().zip(b).map(|(x, y)| (*x as i16 * *y as i16) as i32).sum()
}

/// Best first; equal scores put the lower id first so results never jump around.
fn order(a: &(i32, u32), b: &(i32, u32)) -> std::cmp::Ordering {
    b.0.cmp(&a.0).then(a.1.cmp(&b.1))
}

fn best_in(faces: &[i8], first_id: u32, q: &[i8; DIM], k: usize) -> Vec<(i32, u32)> {
    let mut best: Vec<(i32, u32)> = Vec::with_capacity(k + 1);
    for (i, face) in faces.chunks_exact(DIM).enumerate() {
        let hit = (dot(face, q), first_id + i as u32);
        if best.len() == k && order(&hit, &best[k - 1]).is_ge() {
            continue;
        }
        let at = best.partition_point(|b| order(b, &hit).is_lt());
        best.insert(at, hit);
        best.truncate(k);
    }
    best
}

impl FaceIndex {
    pub fn with_capacity(n: usize) -> FaceIndex {
        FaceIndex { data: Vec::with_capacity(n * DIM) }
    }

    /// Returns the new face's id, or `None` if the fingerprint is empty or broken.
    pub fn push(&mut self, v: &[f32; DIM]) -> Option<u32> {
        let id = self.len() as u32;
        self.data.extend_from_slice(&pack(v)?);
        Some(id)
    }

    /// The `k` best faces scoring at least `min_score`, best first.
    pub fn search(&self, v: &[f32; DIM], k: usize, threads: usize, min_score: f32) -> Vec<FaceHit> {
        let (n, k) = (self.len(), k.min(self.len()));
        let Some(q) = pack(v).filter(|_| k > 0) else { return Vec::new() };
        let per_thread = n.div_ceil(threads.max(1));
        let mut best: Vec<(i32, u32)> = std::thread::scope(|s| {
            let parts: Vec<_> = self
                .data
                .chunks(per_thread * DIM)
                .enumerate()
                .map(|(t, part)| s.spawn(move || best_in(part, (t * per_thread) as u32, &q, k)))
                .collect();
            parts.into_iter().flat_map(|p| p.join().expect("face search thread")).collect()
        });
        best.sort_unstable_by(order);
        best.truncate(k);
        best.into_iter()
            .map(|(dot, face)| FaceHit { face, score: (dot as f32 / (127.0 * 127.0)).clamp(-1.0, 1.0) })
            .filter(|hit| hit.score >= min_score)
            .collect()
    }

    pub fn len(&self) -> usize {
        self.data.len() / DIM
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    /// Memory used by the fingerprints.
    pub fn bytes(&self) -> usize {
        self.data.len()
    }
}
