[Français](../fr/charger-settings.md) · [All guides](README.md)

# The controller settings

The **controller** is the part of the charger that runs the charge and the safety checks; Nova drives it. This guide explains its settings. It is for the installer, or whoever knows the installer password.

[Maximum currents](#the-three-maximum-currents) · [Voltage](#voltage-level) · [Cable](#cable-detection) · [Safety](#safety) · [Calibration](#current-calibration) · [Restart](#restart-the-controller)

Each setting is saved by itself, and the page then shows the value read back from the charger. Unplug the car before you change a setting of the controller: while it is plugged in, they are greyed out. **Not available on this charger** or **This charger cannot change this setting.**: your charger does not offer it.

## The three maximum currents

They are under **Settings** > **Electrical installation**: the first under **Nova settings**, the other two under **Controller settings (EVSE module)**. Example: a 20 A circuit and a 32 A charger.

| Setting | What it protects | In the example |
|---|---|---|
| **Maximum current of the circuit** | the wiring and the breaker: Nova never asks for more. This is the one to change if the circuit changes | 20 |
| **Controller maximum** | the circuit at all times, also while Nova does not control the charger, for example just after a restart | 20 or less |
| **Hardware maximum** | the charger itself | 32 |

- The slider of the circuit stops at the hardware maximum: the charger cannot give more. That of the controller stops at the lower of the two. To raise it, raise the circuit's first, if the wiring and the breaker allow it.
- Keep the controller maximum no higher than the circuit's. Below it, it limits charging too. Above it, the page warns you.
- The hardware maximum is the rating printed on the charger, **not that of the circuit**. It can be set **only once**, and only if it never was: otherwise the page shows it without letting you change it. **Save** works only once you have moved the slider, even back to the same value. A value that is too low can never be put right.

## Voltage level

**120 V** or **208–240 V** (the case in Europe). To change it, first choose the **Off** mode on the **Charge** screen. Then check the controller maximum before you leave **Off**.

## Cable detection

The charger then reads how much current the charging cable can carry.

- **Turn it on** for a socket that takes a removable cable.
- **Leave it off** if the cable is attached to the charger: it may refuse to charge, with the fault **No cable rating found**. Then unplug the car and turn it off.

When the cable carries less than the other limits, the Charge screen shows **The cable limits charging to …**. The lowest limit always wins ([the messages](troubleshooting.md#why-is-charging-limited-or-paused)).

## Safety

**Settings** > **Safety** always asks for the password. Leave every check on. **A check that keeps failing is a reason to call an electrician, not to turn it off.**

| Check | What it does | Without it |
|---|---|---|
| **GFCI self-test** | checks that the charger's protection against current leaks works | that protection is no longer checked |
| **Diode check** | makes sure a real vehicle is at the end of the cable | the charger no longer does |
| **Ventilation check** | refuses to charge a vehicle that asks for a ventilated room | it charges it too |
| **Ground check** | checks the earth connection | the charger may charge without earth |
| **Stuck relay check** | checks that the charger's internal switch opens | the plug can stay live without a vehicle, and nothing tells you |
| **Temperature check** | lowers or stops the charge when the charger is too hot | it no longer does |
| **Overcurrent check** | stops a vehicle that draws more than allowed | it is no longer stopped |
| **Start-up lock** | after a restart, the charger waits for Nova before it charges | the charger may start a charge by itself, even in **Off** or paused, at its own maximum, until Nova takes over |

To turn a check off, read the sentence shown, then press **Turn off**. The charger then shows the warning **A safety check is off**, except for the GFCI self-test. To turn the **Start-up lock** off, the page may ask you to choose the **Off** mode first.

- **GFCI self-test**: turn it off only if the circuit has its own GFCI. Then [restart the controller](#restart-the-controller) before the next charge.
- **Stuck relay**: if the relay is stuck, the plug can be live now. Switch the circuit off at the breaker and have the relay checked.
- **Temperature and overcurrent**: on some controllers these two checks are a single setting. Turning one off, or on, then does the same to the other, and the page shows both. If the overcurrent check does not come back on, turn the temperature check on first.
- If the charger still reports a fault after a check was turned off, the page asks you to restart the controller.

**Fault counters**: a number that goes up means a problem, call an electrician ([what they count](troubleshooting.md#the-charger-health)). **Reset to zero** also erases the controller's own energy total; Nova's is kept.

## Current calibration

Under **Settings** > **Energy counter**. The counted energy, load shedding and the overcurrent check rely on this measurement: change it only if a clamp meter shows a difference.

- **Scale factor**: the higher it is, the larger the measured current.
- **Offset (mA)**: a fixed correction in milliamps, subtracted from the measured current. Most of the time, keep the value shown.

A clamp meter measures a single wire, in a panel or an enclosure: leave it to an electrician.

1. **Write down both values shown**, for example 220 and 0.
2. Start a charge. Compare **Measured current** (Charge screen, **Details**) with the clamp meter: for example Nova 15 A, clamp 16 A.
3. Unplug the car. Here Nova reads too low: raise the factor a little, for example to 230. If Nova read too high, lower it. Press **Save**.
4. Plug in again, compare again and adjust until the two values are close.

**To go back**, type the values you wrote down and save. Some older controllers store a negative offset wrongly: the value shown after saving is then not the one you typed. Type 0 as the offset and save.

## Screen type

Under **Settings** > **Light and screen**, **Screen type**: choose **Colour** or **Monochrome**, to match your charger's screen.

## Restart the controller

Under **Settings** > **Firmware**, press **Restart the controller**, then **Confirm restart**. Allow up to 25 seconds.

It is useful after a failed GFCI self-test, or after a check was turned off. It does not restart Nova, changes no setting and repairs nothing: if the cause is still there, the fault comes back. Unless the **Start-up lock** is on, a charge stopped with the charger's button can start again.

| Message | What to do |
|---|---|
| **Pause the charge first.** | Press **Pause** on the Charge screen |
| **Unplug the vehicle first.** | Unplug it. With a stuck relay fault, switch the circuit off at the breaker before you touch the plug |
| **Wait a minute, then try again.** | Wait |
| **Switch the circuit off at the breaker and have the relay checked.** | Do so, without trying again |
| **Switch the charger off and on at the breaker.** | Do so. This cancels a pause |
| **The reply was lost.** | The restart may have happened. Look at the Charge screen before trying again |
| **It reports a fault: …** | The controller restarted but a fault remains: see [troubleshooting](troubleshooting.md#if-something-is-wrong) |
