//! One value per time bucket over the last buckets (design D6): bounded memory whatever the
//! turn rate.

use core::ops::Range;

/// The value of an empty bucket: no limit.
pub(super) const NO_LIMIT_MA: u32 = u32::MAX;

/// The values of the last `N` buckets, the present one included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Window<const N: usize> {
    /// Bucket `n` is at `n % N`.
    values: [u32; N],
    /// The newest bucket written; `None`: every bucket is empty.
    newest: Option<u64>,
}

impl<const N: usize> Window<N> {
    pub(super) const EMPTY: Self = Window {
        values: [NO_LIMIT_MA; N],
        newest: None,
    };

    pub(super) fn is_empty(&self) -> bool {
        self.newest.is_none()
    }

    /// Adds `value` to `bucket`, joined by `merge` with what it holds.
    pub(super) fn push(&mut self, bucket: u64, value: u32, merge: fn(u32, u32) -> u32) {
        match self.newest {
            Some(newest) if bucket <= newest => {
                let held = &mut self.values[slot(newest, N)];
                *held = merge(*held, value);
                return;
            }
            Some(newest) => {
                for empty in skipped(newest, bucket, N) {
                    self.values[slot(empty, N)] = NO_LIMIT_MA;
                }
            }
            None => {}
        }
        self.values[slot(bucket, N)] = value;
        self.newest = Some(bucket);
    }

    pub(super) fn values(&self) -> impl Iterator<Item = u32> + '_ {
        self.values.iter().copied()
    }
}

/// The place of a bucket in a ring of `len`.
pub(super) fn slot(bucket: u64, len: usize) -> usize {
    (bucket % len as u64) as usize
}

/// The buckets without a value between `newest` and the later `bucket` that a ring of `len`
/// still holds: each place once at most, however long the gap.
pub(super) fn skipped(newest: u64, bucket: u64, len: usize) -> Range<u64> {
    (newest + 1).max(bucket.saturating_sub(len as u64 - 1))..bucket
}
