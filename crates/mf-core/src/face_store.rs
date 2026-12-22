//! The face index the whole app shares: read from the encrypted library after the window opens,
//! kept in memory, and never written anywhere else.

use crate::faces::{FaceHit, FaceIndex, DIM};
use crate::library::Library;
use rusqlite::{params, Result};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// Fewer unsorted faces than this are read so quickly that sorting is not worth it.
const SORT_FROM: usize = 20_000;
/// Faces in one cell, on average.
const PER_CELL: usize = 1_000;
const MOST_CELLS: usize = 1_024;

/// Only the scan thread adds, removes and sorts. Any thread may search, also while the scan
/// thread is sorting.
#[derive(Default)]
pub struct FaceStore(RwLock<FaceIndex>, AtomicBool);

fn as_print(bytes: &[u8]) -> Option<[i8; DIM]> {
    let bytes: &[u8; DIM] = bytes.try_into().ok()?;
    Some(bytes.map(|x| x as i8))
}

/// Faces whose fingerprints are from the matcher in use.
const READY: &str = "file NOT IN (SELECT file FROM face_checks WHERE fault = 'print again')";

impl FaceStore {
    fn read(&self) -> RwLockReadGuard<'_, FaceIndex> {
        self.0.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, FaceIndex> {
        self.0.write().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn load(lib: &Library) -> Result<FaceStore> {
        let store = FaceStore::default();
        store.fill(lib)?;
        Ok(store)
    }

    /// Reads all faces again from the library. Searches use the old ones until it is done.
    pub fn fill(&self, lib: &Library) -> Result<()> {
        // One view of the library, so the counts fit the faces.
        let view = lib.connection().unchecked_transaction()?;
        let centres: Vec<Option<[i8; DIM]>> = view
            .prepare("SELECT centre FROM face_cells ORDER BY cell")?
            .query_map([], |r| Ok(as_print(&r.get::<_, Vec<u8>>(0)?)))?
            .collect::<Result<_>>()?;
        // Damaged or missing cells: everything counts as unsorted and is still found.
        let centres: Vec<i8> = centres.into_iter().collect::<Option<Vec<_>>>().unwrap_or_default().concat();
        let cells = centres.len() / DIM;
        let mut counts = vec![0usize; cells];
        let mut total = 0;
        let mut rows = view.prepare(&format!("SELECT cell, count(*) FROM faces WHERE {READY} GROUP BY cell"))?;
        let mut rows = rows.query([])?;
        while let Some(r) = rows.next()? {
            let n = r.get::<_, i64>(1)? as usize;
            total += n;
            if let Some(count) = r.get::<_, Option<i64>>(0)?.and_then(|c| counts.get_mut(c as usize)) {
                *count += n;
            }
        }
        // Each face goes straight to its place, so nothing is held twice.
        let mut filling = FaceIndex::filling(centres, &counts, total);
        let mut faces = view.prepare(&format!("SELECT id, cell, print FROM faces WHERE {READY}"))?;
        let mut faces = faces.query([])?;
        while let Some(r) = faces.next()? {
            let cell = r.get::<_, Option<i64>>(1)?.map(|c| c as usize).filter(|c| *c < cells);
            if let (Ok(id), Some(print)) = (u32::try_from(r.get::<_, i64>(0)?), as_print(r.get_ref(2)?.as_blob()?)) {
                filling.place(id, cell, &print);
            }
        }
        *self.write() = filling.finish();
        self.1.store(true, Ordering::Release);
        Ok(())
    }

    /// The `k` most alike faces scoring at least `min_score`, best first. A face deleted from
    /// the library may still be named until the next opening: look it up before using it.
    pub fn near(&self, print: &[i8; DIM], k: usize, threads: usize, min_score: f32) -> Vec<FaceHit> {
        self.read().search_packed(print, k, threads, min_score)
    }

    pub fn add(&self, faces: &[(i64, [i8; DIM])]) {
        let mut index = self.write();
        for (id, print) in faces {
            if let Ok(id) = u32::try_from(*id) {
                index.insert(id, print);
            }
        }
    }

    pub fn remove(&self, ids: &[i64]) {
        let ids: HashSet<u32> = ids.iter().filter_map(|id| u32::try_from(*id).ok()).collect();
        self.write().remove(&ids);
    }

    pub fn clear(&self) {
        *self.write() = FaceIndex::default();
    }

    /// Whether the faces have been read from the library, so an empty answer means "none".
    pub fn is_ready(&self) -> bool {
        self.1.load(Ordering::Acquire)
    }

    pub fn len(&self) -> usize {
        self.read().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Faces not sorted into cells yet. Every search reads all of them.
    pub fn unsorted(&self) -> usize {
        self.read().unsorted()
    }

    /// Memory used by the faces.
    pub fn bytes(&self) -> usize {
        self.read().bytes()
    }

    /// Sorts the faces into cells again if many are new, and saves the cells. Returns whether
    /// it did. Searches go on meanwhile.
    pub fn organise_if_needed(&self, lib: &mut Library) -> Result<bool> {
        let sorted = {
            let index = self.read();
            let (all, new) = (index.len(), index.unsorted());
            if new <= SORT_FROM || new * 10 <= all {
                return Ok(false);
            }
            index.sorted((all / PER_CELL).clamp(1, MOST_CELLS), 1)
        };
        *self.write() = sorted;
        let index = self.read();
        // The centres go first and come back last: cut short in between, the library has no
        // cells and all faces are simply read as unsorted.
        lib.connection().execute("DELETE FROM face_cells", [])?;
        let places: Vec<(u32, usize)> = index.places().collect();
        for part in places.chunks(20_000) {
            let tx = lib.transaction()?;
            for (id, cell) in part {
                tx.prepare_cached("UPDATE faces SET cell = ? WHERE id = ?")?.execute(params![*cell as i64, id])?;
            }
            tx.commit()?;
        }
        let tx = lib.transaction()?;
        for (cell, centre) in index.centres().enumerate() {
            let bytes: Vec<u8> = centre.iter().map(|x| *x as u8).collect();
            tx.execute("INSERT INTO face_cells (cell, centre) VALUES (?, ?)", params![cell as i64, bytes])?;
        }
        tx.commit()?;
        Ok(true)
    }
}
