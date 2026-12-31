# Limit exceeded signal

Optional. Your meter or home automation says **ON** when your subscribed power is exceeded, else **OFF**. It can only lower the current.

With no meter value over the limit within the delay, charging drops to 6 A. A 7.4 kW car is there after at most 23 seconds, 38 with a late value. Keep 15 seconds. 10 gives more margin on 6 kVA (18 and 28 seconds).

At 6 A, the signal pauses charging only without recent meter values, and then until it goes off, even if the meter comes back at once.

Use the same limit for the signal and in Nova.

Send the signal with every meter message, on and off alike, never with a timer that repeats the last state. An ON not sent again lasts 15 minutes at most.

[Full guide](../../en/load-shedding.md#the-limit-exceeded-signal)
