# Streaming engine

Second Screen runs [Rubylight](https://github.com/RamazanKara/Rubylight) 7.9.3 (GPL-3.0) with one change,
[live-mute.patch](live-mute.patch): a device's `audio_muted` setting silences its running stream, so sound can
move between devices without reconnecting.

[The workflow](../.github/workflows/engine.yml) builds `butterpollo.exe` from the official source plus that patch.
