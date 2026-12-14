# The native library registers NativeBridge's methods by name and calls these classes by name: an app that shrinks its code
# must keep them as they are.
-keep class com.stykanimate.engine.NativeBridge { *; }
-keep class com.stykanimate.engine.StykException { <init>(java.lang.String); }
-keep class com.stykanimate.engine.StykPanicException { <init>(java.lang.String); }
-keep interface com.stykanimate.engine.StageListener { *; }
-keep class com.stykanimate.engine.NativeCoreListener { void onFacts(long, boolean); void onStageEvent(int, java.lang.String); }
-keep class com.stykanimate.engine.AndroidBridge { public <methods>; }
-keep class com.stykanimate.engine.ClipboardTooLargeException
# The library compares the schema's hash with this field when it loads.
-keep class com.stykanimate.engine.generated.Wire { long SCHEMA_HASH; }
