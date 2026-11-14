use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use parking_lot::Mutex;

/// Unique key identifying a rendered PDF page or thumbnail at a quantized DPI/zoom bucket.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RenderKey {
    pub doc_id: u64,
    pub page_index: usize,
    /// Target pixel width rounded to avoid cache thrashing on smooth zoom.
    pub target_width: u32,
    /// View rotation in degrees (0, 90, 180, 270).
    pub rotation_deg: u16,
}

/// RGBA8 bitmap ready for upload to GPU textures or UI image handles.
#[derive(Debug, Clone)]
pub struct RenderedBitmap {
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGBA8 pixel buffer (`width * height * 4` bytes).
    pub rgba: Arc<Vec<u8>>,
}

impl RenderedBitmap {
    #[must_use]
    pub fn byte_size(&self) -> usize {
        self.rgba.len()
    }
}

/// Thread-safe byte-bounded LRU cache for rendered pages and thumbnails.
#[derive(Debug)]
pub struct PageCache {
    max_bytes: usize,
    inner: Mutex<CacheInner>,
}

#[derive(Debug, Default)]
struct CacheInner {
    current_bytes: usize,
    entries: HashMap<RenderKey, RenderedBitmap>,
    lru_order: VecDeque<RenderKey>,
}

impl PageCache {
    /// Creates a new LRU cache with the given maximum memory budget in bytes.
    #[must_use]
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            inner: Mutex::new(CacheInner::default()),
        }
    }

    /// Retrieves a cached bitmap and promotes it to most-recently-used.
    pub fn get(&self, key: &RenderKey) -> Option<RenderedBitmap> {
        let mut inner = self.inner.lock();
        let bitmap = inner.entries.get(key)?.clone();
        if let Some(pos) = inner.lru_order.iter().position(|k| k == key) {
            inner.lru_order.remove(pos);
        }
        inner.lru_order.push_back(key.clone());
        Some(bitmap)
    }

    /// Inserts a rendered bitmap, evicting least-recently-used entries if over budget.
    pub fn insert(&self, key: RenderKey, bitmap: RenderedBitmap) {
        let size = bitmap.byte_size();
        if size > self.max_bytes {
            return;
        }

        let mut inner = self.inner.lock();
        if let Some(prev) = inner.entries.remove(&key) {
            inner.current_bytes = inner.current_bytes.saturating_sub(prev.byte_size());
            if let Some(pos) = inner.lru_order.iter().position(|k| k == &key) {
                inner.lru_order.remove(pos);
            }
        }

        while inner.current_bytes + size > self.max_bytes {
            let Some(oldest) = inner.lru_order.pop_front() else {
                break;
            };
            if let Some(removed) = inner.entries.remove(&oldest) {
                inner.current_bytes = inner.current_bytes.saturating_sub(removed.byte_size());
            }
        }

        inner.current_bytes += size;
        inner.entries.insert(key.clone(), bitmap);
        inner.lru_order.push_back(key);
    }

    /// Invalidates all cached renders belonging to a specific document.
    pub fn invalidate_document(&self, doc_id: u64) {
        let mut inner = self.inner.lock();
        inner.lru_order.retain(|k| k.doc_id != doc_id);
        let keys_to_remove: Vec<RenderKey> = inner
            .entries
            .keys()
            .filter(|k| k.doc_id == doc_id)
            .cloned()
            .collect();
        for key in keys_to_remove {
            if let Some(removed) = inner.entries.remove(&key) {
                inner.current_bytes = inner.current_bytes.saturating_sub(removed.byte_size());
            }
        }
    }

    /// Returns total bytes currently occupied in the cache.
    pub fn current_bytes(&self) -> usize {
        self.inner.lock().current_bytes
    }

    /// Returns the number of cached entries.
    pub fn len(&self) -> usize {
        self.inner.lock().entries.len()
    }

    /// Returns `true` if no entries are cached.
    pub fn is_empty(&self) -> bool {
        self.inner.lock().entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_bitmap(bytes: usize) -> RenderedBitmap {
        RenderedBitmap {
            width: 10,
            height: 10,
            rgba: Arc::new(vec![255; bytes]),
        }
    }

    fn key(page_index: usize) -> RenderKey {
        RenderKey {
            doc_id: 1,
            page_index,
            target_width: 800,
            rotation_deg: 0,
        }
    }

    #[test]
    fn evicts_least_recently_used_when_budget_exceeded() {
        let cache = PageCache::new(100);
        cache.insert(key(0), make_bitmap(40));
        cache.insert(key(1), make_bitmap(40));
        // Touch page 0 so page 1 becomes least recently used.
        assert!(cache.get(&key(0)).is_some());

        cache.insert(key(2), make_bitmap(40));

        assert!(cache.get(&key(0)).is_some());
        assert!(cache.get(&key(1)).is_none());
        assert!(cache.get(&key(2)).is_some());
        assert_eq!(cache.current_bytes(), 80);
    }

    #[test]
    fn invalidates_entire_document() {
        let cache = PageCache::new(200);
        cache.insert(key(0), make_bitmap(50));
        cache.insert(
            RenderKey {
                doc_id: 2,
                page_index: 0,
                target_width: 800,
                rotation_deg: 0,
            },
            make_bitmap(50),
        );

        cache.invalidate_document(1);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.current_bytes(), 50);
    }
}
