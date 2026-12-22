//! One value per time bucket over the last buckets (design D6): bounded memory whatever the
//! turn rate.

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
                let held = &mut self.values[slot::<N>(newest)];
                *held = merge(*held, value);
                return;
            }
            Some(newest) => {
                // At most every bucket once, however long the gap.
                let first = (newest + 1).max(bucket.saturating_sub(N as u64 - 1));
                for skipped in first..bucket {
                    self.values[slot::<N>(skipped)] = NO_LIMIT_MA;
                }
            }
            None => {}
        }
        self.values[slot::<N>(bucket)] = value;
        self.newest = Some(bucket);
    }

    pub(super) fn values(&self) -> impl Iterator<Item = u32> + '_ {
        self.values.iter().copied()
    }
}

fn slot<const N: usize>(bucket: u64) -> usize {
    (bucket % N as u64) as usize
}
