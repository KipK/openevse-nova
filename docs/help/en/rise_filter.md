# Wait before raising the current

Nova waits at least this long before it charges faster. The power must stay free during all that time, and a new meter value must confirm it.

**Keep 60.**

Example: an oven switches on and off every minute or so. Without this wait, the charge would go up and down with it.

- **Shorter**: if the meter values arrive late, the house can go over your limit.
- **Longer**: the charge takes more time to speed up again.

This wait does not delay the other changes. When the house uses too much, Nova slows the charge at the next meter value. After a pause, it does not wait for this time either.

[Full guide](../../en/load-shedding.md#the-other-settings)
