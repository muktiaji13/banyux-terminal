use std::collections::VecDeque;

use crate::cell::Row;

pub const DEFAULT_SCROLLBACK_LINES: usize = 10_000;
pub const MAX_SCROLLBACK_LINES: usize = 100_000;

#[derive(Debug, Clone)]
pub struct ScrollbackBuffer {
    rows: VecDeque<Row>,
    capacity: usize,
    total_pushed: u64,
    evicted_count: u64,
}

impl Default for ScrollbackBuffer {
    fn default() -> Self {
        Self::new(DEFAULT_SCROLLBACK_LINES)
    }
}

impl ScrollbackBuffer {
    pub fn new(capacity: usize) -> Self {
        let clamped = capacity.min(MAX_SCROLLBACK_LINES);
        Self {
            rows: VecDeque::with_capacity(clamped.min(1024)),
            capacity: clamped,
            total_pushed: 0,
            evicted_count: 0,
        }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn set_capacity(&mut self, new_capacity: usize) {
        let clamped = new_capacity.min(MAX_SCROLLBACK_LINES);
        self.capacity = clamped;
        while self.rows.len() > self.capacity {
            self.rows.pop_front();
            self.evicted_count += 1;
        }
    }

    pub fn push(&mut self, row: Row) -> bool {
        if self.capacity == 0 {
            return false;
        }
        let evicted = if self.rows.len() >= self.capacity {
            self.rows.pop_front();
            self.evicted_count += 1;
            true
        } else {
            false
        };
        self.rows.push_back(row);
        self.total_pushed += 1;
        evicted
    }

    pub fn pop_newest(&mut self) -> Option<Row> {
        self.rows.pop_back()
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn total_pushed(&self) -> u64 {
        self.total_pushed
    }

    pub fn evicted_count(&self) -> u64 {
        self.evicted_count
    }

    pub fn get(&self, index: usize) -> Option<&Row> {
        self.rows.get(index)
    }

    pub fn iter(&self) -> std::collections::vec_deque::Iter<'_, Row> {
        self.rows.iter()
    }

    pub fn clear(&mut self) {
        self.evicted_count += self.rows.len() as u64;
        self.rows.clear();
    }

    pub fn approx_memory_bytes(&self) -> usize {
        self.rows.iter().map(Row::approx_heap_bytes).sum::<usize>()
            + self.rows.capacity() * std::mem::size_of::<Row>()
    }
}
