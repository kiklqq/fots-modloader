use super::*;

#[test]
fn handles_multiline_tooltip_backing_fields_static_and_const() {
    let dump = r#"// Image 1: Assembly-CSharp.dll - 100
// Namespace: Proto
public class GameManager : Actor // TypeDefIndex: 101
{
	// Fields
	[Tooltip("Line one.

Line two with [brackets].")]
	public bool isPlaying; // 0x311
	[CompilerGenerated]
	private ActionManager <actionManager>k__BackingField; // 0x320
	private static GameManager instance; // 0x0
	private const int MaxCount = 10;
}

// Namespace: 
[CompilerGenerated]
private sealed class GameManager.<>c // TypeDefIndex: 102
{
	// Fields
	public static readonly GameManager.<>c <>9; // 0x0
}

// Namespace: 
public class GameManager.DefaultActors // TypeDefIndex: 103
{
	// Fields
	public int id; // 0x10
}
"#;
    let script = r#"{"ScriptMethod":[]}"#;
    let parsed = parse_sdk(dump, script).unwrap();
    assert_eq!(parsed.types.len(), 2);
    let gm = &parsed.types[0];
    assert_eq!(gm.assembly, "Assembly-CSharp.dll");
    assert_eq!(gm.namespace, "Proto");
    assert_eq!(gm.name, "GameManager");
    assert_eq!(gm.instance_fields.len(), 2);
    assert_eq!(gm.instance_fields[0].rust_const_name, "IS_PLAYING");
    assert_eq!(gm.instance_fields[0].offset, 0x311);
    assert_eq!(
        gm.instance_fields[1].rust_const_name,
        "ACTION_MANAGER_BACKING"
    );
    assert_eq!(gm.instance_fields[1].offset, 0x320);
    assert_eq!(gm.static_fields.len(), 1);
    assert_eq!(gm.static_fields[0].rust_const_name, "INSTANCE");
    assert_eq!(gm.static_fields[0].offset, 0x0);

    let nested = &parsed.types[1];
    assert_eq!(nested.namespace, "Proto");
    assert_eq!(nested.name, "GameManager.DefaultActors");
    assert_eq!(nested.instance_fields[0].offset, 0x10);
}

#[test]
fn handles_namespace_collisions_overloads_and_icf_flagging() {
    let dump = r#"// Image 1: Assembly-CSharp.dll - 10
// Image 8: UnityEngine.CoreModule.dll - 20
// Image 23: UnityEngine.TextCoreTextEngineModule.dll - 30
// Namespace: Proto
public class Character // TypeDefIndex: 10
{
	// Fields
	public bool flag; // 0x10
}
// Namespace: UnityEngine.TextCore.Text
public class Character // TypeDefIndex: 30
{
	// Fields
	public int glyph; // 0x10
}
// Namespace: UnityEngine
public class GameObject // TypeDefIndex: 20
{
	// Fields
}
"#;
    let script = r#"{
  "ScriptMethod": [
    {"Address": 4379328, "Name": "Proto.Character$$Awake", "Signature": "void Proto_Character__Awake (void* __this, const MethodInfo* method);"},
    {"Address": 4379328, "Name": "Other.Type$$Awake", "Signature": "void Other_Type__Awake (void* __this, const MethodInfo* method);"},
    {"Address": 45224992, "Name": "UnityEngine.GameObject$$GetComponent", "Signature": "void* GO__GetComponent (void* __this, void* type, const MethodInfo* method);"},
    {"Address": 45225100, "Name": "UnityEngine.GameObject$$GetComponent", "Signature": "void* GO__GetComponent2 (void* __this, void* type, int32_t a, const MethodInfo* method);"}
  ]
}"#;
    let parsed = parse_sdk(dump, script).unwrap();
    assert_eq!(parsed.types.len(), 2);
    assert!(
        parsed
            .types
            .iter()
            .any(|t| t.full_name() == "Proto.Character")
    );
    assert!(
        !parsed
            .types
            .iter()
            .any(|t| t.namespace == "UnityEngine.TextCore.Text")
    );

    let awake = parsed
        .methods
        .iter()
        .find(|m| m.type_full_name == "Proto.Character" && m.raw_name == "Awake")
        .unwrap();
    assert_eq!(awake.rva, 0x42D2C0);
    assert!(awake.icf_shared);

    let go_methods: Vec<&MethodEntry> = parsed
        .methods
        .iter()
        .filter(|m| m.type_full_name == "UnityEngine.GameObject")
        .collect();
    assert_eq!(go_methods.len(), 2);
    assert_eq!(go_methods[0].rust_const_name, "GET_COMPONENT_A2");
    assert_eq!(go_methods[1].rust_const_name, "GET_COMPONENT_A3");
    assert!(!go_methods[0].icf_shared);
}

#[test]
fn handles_unescaped_backslash_and_quotes_in_attributes() {
    let dump = r#"// Image 1: Unity.InputSystem.dll - 10
// Image 2: UnityEngine.CoreModule.dll - 20
// Namespace: UnityEngine.InputSystem
public struct KeyboardState // TypeDefIndex: 10
{
	// Fields
	[InputControl(name = "backslash", displayName = "\", layout = "Key", bit = 10)]
	[Tooltip("Set to "Manual" mode.
Don't panic.")]
	public byte keys; // 0x0
}
// Namespace: UnityEngine
internal class FailedToLoadScriptObject : Object // TypeDefIndex: 19
{}
// Namespace: UnityEngine
public sealed class GameObject : Object // TypeDefIndex: 20
{
	// Fields
}
"#;
    let script = r#"{"ScriptMethod":[]}"#;
    let parsed = parse_sdk(dump, script).unwrap();
    assert_eq!(parsed.total_dump_types, 3);
    assert!(
        parsed
            .types
            .iter()
            .any(|t| t.full_name() == "UnityEngine.GameObject")
    );
}
