use std::collections::VecDeque;
use uuid::Uuid;

/// FIFO metadata queue. It does not start or simulate a transfer.
#[derive(Debug, Default)]
pub struct DownloadQueue {
    ids: VecDeque<Uuid>,
}

impl DownloadQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns false for duplicate IDs, keeping queue operations idempotent.
    pub fn enqueue(&mut self, id: Uuid) -> bool {
        if self.ids.contains(&id) {
            return false;
        }
        self.ids.push_back(id);
        true
    }

    pub fn dequeue(&mut self) -> Option<Uuid> {
        self.ids.pop_front()
    }

    pub fn remove(&mut self, id: Uuid) -> bool {
        if let Some(index) = self.ids.iter().position(|candidate| *candidate == id) {
            self.ids.remove(index);
            true
        } else {
            false
        }
    }

    pub fn contains(&self, id: Uuid) -> bool {
        self.ids.contains(&id)
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn clear(&mut self) {
        self.ids.clear();
    }

    pub fn iter(&self) -> impl Iterator<Item = &Uuid> {
        self.ids.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_is_fifo_and_rejects_duplicates() {
        let mut queue = DownloadQueue::new();
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        assert!(queue.enqueue(first));
        assert!(queue.enqueue(second));
        assert!(!queue.enqueue(first));
        assert_eq!(queue.dequeue(), Some(first));
        assert!(queue.remove(second));
        assert!(queue.is_empty());
    }
}
