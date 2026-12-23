# Meter value is too old after

After this time without a new value, Nova stops trusting the meter. It then does what you chose under **When meter values stop arriving**. Solar charging shares this setting: the car then charges at 6 A for the hold time, then pauses.

Choose about **three times** the time between two values. One missing value then does no harm.

- A value every 30 seconds: type 90.
- A value every 10 seconds: type 30.

To find that time, open **Measurements** and watch the age on the **Grid power** row for a few minutes, or on the current row if you use a current limit. It goes back to zero at each new value. The highest age you see is the time between two values. If it often passes several minutes, your meter does not send at a fixed interval: see the guide.

- **Too short**: the charge pauses or drops to 6 A although the meter works.
- **Too long**: if the meter stops, Nova takes longer to notice it.

**Never let your home automation send an old value again on a timer.** A stopped meter would look alive, and Nova would go on charging with an old value.

[Full guide](../../en/load-shedding.md#the-other-settings)
