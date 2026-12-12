package com.adrianskw.watch.launcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class FavoritesTest {
    private data class Entry(val pkg: String, val cls: String, val label: String)

    @Test
    fun hiddenSetHidesSelfLauncher() {
        assertTrue("com.adrianskw.watch.launcher" in HIDDEN)
    }

    @Test
    fun orderAppsFiltersHiddenDeduplicatesAndPlacesFavoritesBeforeAlphabeticalRest() {
        val entries = sequenceOf(
            Entry("com.adrianskw.watch.launcher", ".MainActivity", "Apps"),
            Entry("com.example.zeta", ".Main", "zeta"),
            Entry("com.example.alpha", ".Main", "Alpha"),
            Entry("com.example.alpha", ".Main", "Alpha duplicate"),
            Entry("com.example.fav2", ".Main", "AAA Second Fav"),
            Entry("com.example.fav1", ".Main", "ZZZ First Fav"),
        )
        val ordered = orderApps(
            entries,
            favorites = listOf("com.example.fav1", "com.example.fav2"),
            hidden = HIDDEN,
            pkg = { it.pkg },
            key = { "${it.pkg}/${it.cls}" },
            label = { it.label },
        )
        assertEquals(
            listOf("com.example.fav1", "com.example.fav2", "com.example.alpha", "com.example.zeta"),
            ordered.map { it.pkg },
        )

        val tileApp = TileApp("Weather", android.content.ComponentName("com.adrianskw.watch.weather", ".MainActivity"), true)
        assertEquals("Weather", tileApp.label)
    }
}
