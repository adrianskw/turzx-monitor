# pixel-watch

Part of the turzx repository; the Turzx phone app and watch companion are in `../android/`.

Custom watch faces, tiles and apps for my Pixel Watch 5, sideloaded over ADB.

```sh
scripts/bootstrap.sh          # once: JDK, Android SDK (you accept licenses), emulator, WFF tools
watch emu                     # boot the Wear OS emulator, or: watch pair / watch connect
watch face watchfaces/slate
watch tile apps/weather WeatherTileService   # tile order: last one added is first
watch tile apps/health HealthTileService
watch shot slate
```

See `CLAUDE.md` for layout and workflow, `HANDOFF.md` for status and open threads.
