package com.stykanimate.engine

import com.stykanimate.engine.generated.Facts
import com.stykanimate.engine.generated.FactsDecoder
import com.stykanimate.engine.generated.Wire
import com.stykanimate.engine.generated.WireMessages
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.BeforeClass
import org.junit.Test
import java.io.File
import java.lang.reflect.Method
import java.lang.reflect.Modifier

/**
 * The generated Kotlin side against the Rust side, both ways, for every record and every message of the schema, by the rule
 * of `engine/crates/styk-android/src/wire/sample.rs` (the same here): for field `f` of item `i`, `v = 10 × (f + 1) + i`; a
 * bool is `(f + i)` even, a u8 `v`, a u16 `1000 + v`, a u32 `100000 + v`, an i32 `-(100000 + v)`, a u64 `10000000000 + v`,
 * an f32 `v + 0.25`, an f64 `v + 0.5`, a string `"<Record>.<f>#<i> é✓"`, a list two items, none two levels down.
 */
class WireTest {
    companion object {
        private val library = System.getProperty("styk.jvmLibrary")?.let(::File)

        @BeforeClass
        @JvmStatic
        fun desktopLibrary() {
            assumeTrue("the library for this computer is not built (npm run android:jvm makes $library)", library?.isFile == true)
        }

        private const val DEPTH = 2
        private val PARTS = listOf("Core", "Registry", "Documents", "Playhead", "Selection", "Timeline", "Notices", "Dialogs", "Jobs", "Stage", "Lifecycle")
    }

    private fun expected(kind: String, field: Int, item: Int, record: String): Any {
        val v = 10 * (field + 1) + item
        return when (kind) {
            "bool" -> (field + item) % 2 == 0
            // As the Rust writer of the rule writes it (`v as u8`): a record's 25th field on wraps round.
            "u8" -> v and 0xff
            "u16" -> 1000 + v
            "u32" -> 100_000 + v
            "i32" -> -(100_000 + v)
            "u64" -> 10_000_000_000L + v
            "f32" -> v + 0.25f
            "f64" -> v + 0.5
            "str" -> "$record.$field#$item é✓"
            else -> error("no rule for $kind")
        }
    }

    /** Checks a generated value against the rule, its lists to their depth; returns how many values it checked. */
    private fun check(value: Any, item: Int, depth: Int): Int {
        val type = value.javaClass
        val kinds = type.getField("KINDS").get(null) as String
        val fields = type.declaredFields.filter { !Modifier.isStatic(it.modifiers) }
        val list = kinds.split(',')
        assertEquals("${type.simpleName}: its fields are the schema's", list.size, fields.size)
        var checked = 0
        fields.forEachIndexed { index, field ->
            field.isAccessible = true
            val found = field.get(value)
            if (list[index] == "list") {
                val items = found as List<*>
                assertEquals("${type.simpleName}.${field.name}", if (depth < DEPTH) 2 else 0, items.size)
                items.forEachIndexed { at, child -> checked += check(child!!, at, depth + 1) }
            } else {
                assertEquals("${type.simpleName}.${field.name} (item $item)", expected(list[index], index, item, type.simpleName), found)
                checked++
            }
        }
        return checked
    }

    @Test
    fun everySectionTheRustWriterMakesReadsBackAsTheGeneratedValues() {
        val sections = NativeBridge.testWireSections()
        assertEquals(Wire.SECTION_COUNT, sections.size)
        val facts = FactsDecoder().update(1, LongArray(Wire.SECTION_COUNT) { 1 }, Array(sections.size) { index -> sections[index].takeIf { it.isNotEmpty() } })
        val values = Facts::class.java.declaredFields.filter { !Modifier.isStatic(it.modifiers) && it.name !in setOf("serial", "revisions", "buffers") }
        assertEquals("one value per section", sections.count { it.isNotEmpty() }, values.size)
        var checked = 0
        for (field in values) {
            field.isAccessible = true
            checked += check(field.get(facts), 0, 0)
        }
        assertTrue("$checked values checked", checked > 150)
    }

    /** Every generated message writer, its parameters by the rule. */
    private fun writers(): List<Pair<Method, String>> = PARTS.flatMap { part ->
        val wire = Class.forName("com.stykanimate.engine.generated.${part}WireKt")
        val numbers = Class.forName("com.stykanimate.engine.generated.${part}Part")
        wire.declaredMethods.filter { it.parameterTypes.firstOrNull() == WireMessages::class.java }.map { method ->
            val name = method.name.replace(Regex("([a-z0-9])([A-Z])"), "$1_$2").uppercase()
            method to numbers.getField("${name}_KINDS").get(null) as String
        }
    }

    @Test
    fun everyMessageTheGeneratedWritersMakeReadsBackInRust() {
        val messages = WireMessages(64)
        val writers = writers()
        for ((method, kinds) in writers) {
            val record = method.name.replaceFirstChar { it.uppercase() }
            val arguments = kinds.split(',').filter { it.isNotEmpty() }.mapIndexed { index, kind -> expected(kind, index, 0, record) }
            method.invoke(null, messages, *arguments.toTypedArray())
        }
        assertEquals(writers.size, messages.count)
        assertEquals("every message reads back in Rust", writers.size, NativeBridge.testWireMessages(messages.buffer, messages.size))
        assertTrue("the batch grew past its first buffer", messages.size > 64)
    }

    @Test
    fun theKotlinSideWasGeneratedFromTheLibrarysSchema() {
        // The library refuses to load otherwise (JNI_OnLoad compares them); this says so where a reader looks first.
        assertEquals(NativeBridge.schemaHash(), Wire.SCHEMA_HASH)
    }
}
