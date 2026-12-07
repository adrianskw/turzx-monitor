---
name: wear-app
description: Build a Wear OS app, tile, or complication data source in Kotlin/Compose for the Pixel Watch, including the custom app drawer. Use for new apps, tiles, complications, or changes to apps/*.
---

# Wear OS apps, tiles, complications

Modules live in `apps/<name>/`. `apps/launcher/` is the reference: a Compose app (curated app
drawer) plus a tile (`FavoritesTileService`).

## New module

`cp -r apps/launcher apps/<name>`, delete `build/`, rename the package directory, and update
`namespace`/`applicationId` (`com.adrianskw.watch.<name>`), manifest entries, and strings.
Settings auto-includes it. Gradle path is `:apps:<name>`.

## Stack (versions in gradle/libs.versions.toml)

- UI: `androidx.wear.compose:compose-material3` (`AppScaffold`, `ScreenScaffold`,
  `TransformingLazyColumn`, `Button`, `ListHeader`, `EdgeButton`). Don't use phone
  `androidx.compose.material3`.
- Tiles: `androidx.wear.tiles` + `androidx.wear.protolayout.material3`
  (`materialScope { primaryLayout(...) }`). Futures via `CallbackToFutureAdapter`.
- Complication providers: `androidx.wear.watchface:watchface-complications-data-source` (`libs.watchface.complications.data.source` is in `gradle/libs.versions.toml`, used by `:android:wear`).
- Check an API's current signature in the dependency jar or the docs before guessing.

## Loop

1. `./gradlew :apps:<name>:testDebugUnitTest :apps:<name>:assembleDebug` until tests and compilation pass (`./gradlew lint test assembleDebug` for everything).
2. App: `watch run apps/<name>`. Tile: `watch tile apps/<name> <ServiceClass>`.
3. `watch shot <name>`, Read it. Drive the UI with the `mobile` MCP (tap/swipe/list
   elements) when the flow needs interaction. Crashes: `watch log -d AndroidRuntime:E '*:S'`.

## App drawer notes

- The system app list on Wear OS 7 can't be replaced. What we control: our own drawer app
  (`apps/launcher`), a Favorites tile, and the order of tiles. Pin apps by editing
  `FAVORITES` in `Favorites.kt`; `watch apps` lists installed package/activity names.
- Note: `apps/health` and `apps/weather` are the active standalone tiles on the watch; `apps/launcher` stays in the repo as the minimal template reference.
