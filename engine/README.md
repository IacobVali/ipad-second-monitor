# Streaming engine

Second Screen runs [Rubylight](https://github.com/RamazanKara/Rubylight) 7.9.3 (GPL-3.0) with one patch,
[second-screen.patch](second-screen.patch):

- A device's `audio_muted` setting silences its running stream, so sound can move between devices without reconnecting.
- Moonlight lists three screens: Second Display, Controls, and Display + Controls.
- The app draws the music and volume controls into the stream and gets the taps on them; the Windows monitor is
  smaller by the same amount. All of this is in `rust/host/stream/src/strip.rs`.
- Controls alone needs no Windows monitor: a blank picture (`capture/blank.rs`) stands in for one.
- A tap on a device's monitor reaches Windows as a finger's touch, not as the mouse, or not at all when the device's
  `taps_off` is set.
- The app can change a running stream's bitrate.
- The PC's volume and mute also apply to the sound sent to a device; VB-CABLE itself ignores them.
- The engine no longer keeps its own memory of where each device's monitor goes, because it could put one on top of the
  main screen. Windows remembers the positions.

[The workflow](../.github/workflows/engine.yml) builds `butterpollo.exe` from the official source plus that patch.
