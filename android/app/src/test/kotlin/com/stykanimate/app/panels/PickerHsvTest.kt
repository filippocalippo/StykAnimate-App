package com.stykanimate.app.panels

import org.junit.Assert.*
import org.junit.Test

class PickerHsvTest {
    @Test fun rgbStaysExactThroughThePlaneAndHueSlider() {
        for (r in 0..255 step 5) for (g in 0..255 step 5) for (b in 0..255 step 5) {
            val source = (r shl 16) or (g shl 8) or b
            assertEquals(source, PickerHsv.from(source).rgb())
        }
        for (value in listOf(0x3567ef, 0x7f7f80, 0xfffffe, 0xff0001, 0x000102)) {
            assertEquals(value, PickerHsv.from(value).rgb())
        }
    }

    @Test fun neutralsRememberHueAndEndpointsDoNotJump() {
        val green = PickerHsv(120f, 1f, 1f)
        assertEquals(0x00ff00, green.rgb())
        assertEquals(120f, PickerHsv.from(0x808080, green).hue, 0f)
        assertEquals(green.copy(brightness = 0f), PickerHsv.from(0, green))
        val red = PickerHsv(360f, 1f, 1f)
        assertEquals(red.rgb(), red.copy(hue = 0f).rgb())
        assertEquals(red, PickerHsv.from(red.rgb(), red))
        assertEquals(0xffff00, green.copy(hue = 60f).rgb())
        assertEquals(0x00ffff, green.copy(hue = 180f).rgb())
        assertEquals(0x0000ff, green.copy(hue = 240f).rgb())
        assertEquals(0xff00ff, green.copy(hue = 300f).rgb())
    }
}
