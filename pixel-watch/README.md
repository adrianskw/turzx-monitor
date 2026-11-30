# pixel-watch

Part of the turzx repository. This Gradle build also builds the Turzx phone app and watch
companion in `../android/` (`watch install android/wear`).

Custom watch faces, tiles and apps for my Pixel Watch 5, sideloaded over ADB.

```sh
scripts/bootstrap.sh          # once: JDK, Android SDK (you accept licenses), emulator, WFF tools
watch emu                     # boot the Wear OS emulator, or: watch pair / watch connect
watch face watchfaces/still
watch tile apps/weather WeatherTileService   # tile order: last one added is first
watch tile apps/health HealthTileService
watch shot still
```

See `CLAUDE.md` for layout and workflow, `watchfaces/still/README.md` for the face, and
`../docs/STATUS.md` for status and open threads.
