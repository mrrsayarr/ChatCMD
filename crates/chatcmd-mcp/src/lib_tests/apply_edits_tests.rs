use super::*;

#[test]
fn fs_apply_edits_harmless_versioned_edits_match_advertised_schema() {
    fn collect_required(value: &Value, out: &mut Vec<Vec<String>>) {
        match value {
            Value::Object(map) => {
                if let Some(Value::Array(items)) = map.get("required") {
                    out.push(
                        items
                            .iter()
                            .filter_map(Value::as_str)
                            .map(ToOwned::to_owned)
                            .collect(),
                    );
                }
                for child in map.values() {
                    collect_required(child, out);
                }
            }
            Value::Array(items) => {
                for child in items {
                    collect_required(child, out);
                }
            }
            _ => {}
        }
    }

    fn runtime_request(arguments: Value) -> chatcmd_runtime::ApplyEditsRequest {
        let parsed: ApplyEditsArgs =
            serde_json::from_value(arguments).expect("advertised-schema edit shape must parse");
        let envelope = into_tool_arguments(parsed);
        let fields = Value::Object(envelope.fields.into_iter().collect());
        serde_json::from_value(fields)
            .expect("MCP arguments must deserialize as the exact runtime request")
    }

    // Harmless byte edit, including the explicit-null opposite-system fields
    // older callers emit; it must reach the runtime with the same shape the
    // approval summary reads (path/expectedVersion/edits[].text).
    let byte = runtime_request(serde_json::json!({
        "path": "notes.txt",
        "expectedVersion": "v1-test-token",
        "coordinateSystem": "byte",
        "edits": [{"startByte": 0, "endByte": 5, "start": null, "end": null, "text": "hello"}]
    }));
    assert_eq!(byte.expected_version, "v1-test-token");
    assert_eq!(
        byte.coordinate_system,
        chatcmd_runtime::EditCoordinateSystem::Byte
    );
    assert_eq!(byte.edits.len(), 1);
    assert_eq!(byte.edits[0].start_byte, Some(0));
    assert_eq!(byte.edits[0].end_byte, Some(5));
    assert_eq!(byte.edits[0].start, None);
    assert_eq!(byte.edits[0].text, "hello");

    let line_column = runtime_request(serde_json::json!({
        "path": "notes.txt",
        "expectedVersion": "v1-test-token",
        "coordinateSystem": "lineColumn",
        "columnEncoding": "utf8CodePoint",
        "edits": [{
            "startByte": null,
            "endByte": null,
            "start": {"line": 1, "column": 1},
            "end": {"line": 1, "column": 6},
            "text": "hello"
        }]
    }));
    assert_eq!(
        line_column.coordinate_system,
        chatcmd_runtime::EditCoordinateSystem::LineColumn
    );
    assert_eq!(
        line_column.column_encoding,
        Some(chatcmd_runtime::EditColumnEncoding::Utf8CodePoint)
    );
    assert_eq!(
        line_column.edits[0]
            .start
            .as_ref()
            .map(|position| (position.line, position.column)),
        Some((1, 1))
    );
    assert_eq!(
        line_column.edits[0]
            .end
            .as_ref()
            .map(|position| (position.line, position.column)),
        Some((1, 6))
    );
    assert_eq!(line_column.edits[0].text, "hello");

    assert!(
        serde_json::from_value::<ApplyEditsArgs>(serde_json::json!({
            "path": "notes.txt",
            "expectedVersion": "v1-test-token",
            "coordinateSystem": "byte",
            "edits": [{"text": "hello"}]
        }))
        .is_err(),
        "coordinate-free edits must not pass MCP deserialization"
    );

    let manifest = canonical_manifest();
    let tools = manifest["tools"].as_array().expect("manifest tools");
    let apply = tools
        .iter()
        .find(|tool| tool["name"] == "fs_apply_edits")
        .expect("fs_apply_edits");
    let schema = apply["schema"].to_string();
    assert!(
        schema.contains("\"minItems\":1"),
        "edits must advertise at least one item: {schema}"
    );
    let mut required = Vec::new();
    collect_required(&apply["schema"], &mut required);
    assert!(
        required.iter().any(
            |fields| fields.iter().any(|field| field.as_str() == "startByte")
                && fields.iter().any(|field| field.as_str() == "endByte")
        ),
        "byte edit item must require startByte/endByte: {required:?}"
    );
    assert!(
        required.iter().any(
            |fields| fields.iter().any(|field| field.as_str() == "start")
                && fields.iter().any(|field| field.as_str() == "end")
        ),
        "lineColumn edit item must require start/end: {required:?}"
    );

    let advertised = McpServer::tool_router().list_all();
    let description = advertised
        .iter()
        .find(|tool| tool.name == "fs_apply_edits")
        .and_then(|tool| tool.description.as_deref())
        .expect("fs_apply_edits description");
    for marker in [
        "versionToken",
        "startByte",
        "columnEncoding=utf8CodePoint",
        "must be absent",
    ] {
        assert!(
            description.contains(marker),
            "fs_apply_edits description missing {marker}: {description}"
        );
    }
}

#[test]
fn fs_apply_edits_rejects_unknown_or_misspelled_edit_and_position_fields() {
    fn args(coordinate_system: &str, edit: Value) -> Value {
        let mut arguments = serde_json::json!({
            "path": "notes.txt",
            "expectedVersion": "v1-test-token",
            "coordinateSystem": coordinate_system,
            "edits": [edit],
        });
        if coordinate_system == "lineColumn" {
            arguments["columnEncoding"] = serde_json::json!("utf8CodePoint");
        }
        arguments
    }

    // Old valid payloads without the opposite-system fields still parse, at
    // MCP level and as a bare position.
    assert!(
        serde_json::from_value::<ApplyEditsArgs>(args(
            "byte",
            serde_json::json!({"startByte": 0, "endByte": 5, "text": "hello"})
        ))
        .is_ok()
    );
    assert!(
        serde_json::from_value::<ApplyEditsArgs>(args(
            "lineColumn",
            serde_json::json!({
                "start": {"line": 1, "column": 1},
                "end": {"line": 1, "column": 6},
                "text": "hello"
            })
        ))
        .is_ok()
    );
    assert!(
        serde_json::from_value::<TextPositionArgs>(
            serde_json::json!({"line": 1, "column": 1})
        )
        .is_ok()
    );

    // Extra properties are rejected at both the edit and the position level,
    // mirroring deny_unknown_fields on the runtime TextEdit/TextPosition.
    assert!(
        serde_json::from_value::<ApplyEditsArgs>(args(
            "byte",
            serde_json::json!({
                "startByte": 0, "endByte": 5, "text": "hello", "bogus": true
            })
        ))
        .is_err(),
        "unknown edit property must be rejected"
    );
    assert!(
        serde_json::from_value::<ApplyEditsArgs>(args(
            "lineColumn",
            serde_json::json!({
                "start": {"line": 1, "column": 1, "bogus": 2},
                "end": {"line": 1, "column": 6},
                "text": "hello"
            })
        ))
        .is_err(),
        "unknown position property must be rejected"
    );
    assert!(
        serde_json::from_value::<TextPositionArgs>(
            serde_json::json!({"line": 1, "column": 1, "bogus": 2})
        )
        .is_err(),
        "unknown bare position property must be rejected"
    );

    // Misspelled properties are rejected, never silently dropped.
    for edit in [
        serde_json::json!({"stratByte": 0, "endByte": 5, "text": "hello"}),
        serde_json::json!({"startByte": 0, "endBytes": 5, "text": "hello"}),
        serde_json::json!({"startByte": 0, "endByte": 5, "texts": "hello"}),
    ] {
        assert!(
            serde_json::from_value::<ApplyEditsArgs>(args("byte", edit)).is_err(),
            "misspelled edit property must be rejected"
        );
    }
    assert!(
        serde_json::from_value::<ApplyEditsArgs>(args(
            "lineColumn",
            serde_json::json!({
                "start": {"line": 1, "colum": 1},
                "end": {"line": 1, "column": 6},
                "text": "hello"
            })
        ))
        .is_err(),
        "misspelled position property must be rejected"
    );
    assert!(
        serde_json::from_value::<TextPositionArgs>(
            serde_json::json!({"line": 1, "colum": 1})
        )
        .is_err(),
        "misspelled bare position property must be rejected"
    );
}

#[test]
fn fs_apply_edits_any_of_branches_are_self_contained_for_narrow_extractors() {
    fn required_contains(schema: &Value, field: &str) -> bool {
        schema["required"]
            .as_array()
            .is_some_and(|fields| fields.iter().any(|value| value.as_str() == Some(field)))
    }

    let advertised = McpServer::tool_router().list_all();
    let tool = advertised
        .iter()
        .find(|tool| tool.name == "fs_apply_edits")
        .expect("fs_apply_edits");
    let schema = Value::Object((*tool.input_schema).clone());
    assert_eq!(schema["type"].as_str(), Some("object"));

    // Simulate a connector that projects only the top-level anyOf branches
    // and discards sibling top-level properties/required (live TypeScript
    // generation once produced {contentRef?, edits} | {contentRef, edits?}).
    let branches = schema["anyOf"]
        .as_array()
        .expect("fs_apply_edits source alternatives");
    assert_eq!(branches.len(), 2, "schema: {schema}");

    let visible_fields = [
        "path",
        "expectedVersion",
        "coordinateSystem",
        "columnEncoding",
        "taskId",
        "turnId",
        "requestId",
        "clientCatalogHash",
        "dryRun",
        "preserveLineEndings",
        "preserveBom",
        "budget",
    ];
    for branch in branches {
        for field in visible_fields {
            assert!(
                branch["properties"].get(field).is_some(),
                "projected branch missing {field}: {branch}"
            );
        }
        for field in ["path", "expectedVersion", "coordinateSystem"] {
            assert!(
                required_contains(branch, field),
                "projected branch must require {field}: {branch}"
            );
        }
    }

    let inline = branches
        .iter()
        .find(|branch| required_contains(*branch, "edits"))
        .expect("inline branch");
    let reference = branches
        .iter()
        .find(|branch| required_contains(*branch, "contentRef"))
        .expect("reference branch");
    assert!(
        !required_contains(inline, "contentRef"),
        "inline branch must not require contentRef: {inline}"
    );
    assert!(
        !required_contains(reference, "edits"),
        "reference branch must not require edits: {reference}"
    );
    assert_eq!(
        inline["properties"]["edits"]["type"].as_str(),
        Some("array")
    );
    assert_eq!(
        reference["properties"]["contentRef"]["type"].as_str(),
        Some("string")
    );

    // Ordinary top-level readers keep the same common fields.
    for field in visible_fields
        .iter()
        .copied()
        .chain(["edits", "contentRef"])
    {
        assert!(
            schema["properties"].get(field).is_some(),
            "top-level schema missing {field}: {schema}"
        );
    }
    for field in ["path", "expectedVersion", "coordinateSystem"] {
        assert!(
            required_contains(&schema, field),
            "top-level schema must require {field}: {schema}"
        );
    }

    // Payloads built from only the projected inline-branch fields still
    // parse, and the task/turn envelope fields survive conversion.
    let parsed: ApplyEditsArgs = serde_json::from_value(serde_json::json!({
        "path": "notes.txt",
        "expectedVersion": "v1-test-token",
        "coordinateSystem": "byte",
        "taskId": "task-1",
        "turnId": "turn-1",
        "requestId": "request-1",
        "edits": [{"startByte": 0, "endByte": 5, "text": "hello"}]
    }))
    .expect("projected inline-branch payload must parse");
    let envelope = into_tool_arguments(parsed);
    assert_eq!(envelope.task_id.as_deref(), Some("task-1"));
    assert_eq!(envelope.turn_id.as_deref(), Some("turn-1"));
    assert_eq!(envelope.request_id, "request-1");

    assert!(
        serde_json::from_value::<ApplyEditsArgs>(serde_json::json!({
            "path": "notes.txt",
            "expectedVersion": "v1-test-token",
            "coordinateSystem": "byte",
            "taskId": "task-1",
            "turnId": "turn-1",
            "contentRef": "blob:v1:test"
        }))
        .is_ok(),
        "projected reference-branch payload must parse"
    );
    assert!(
        serde_json::from_value::<ApplyEditsArgs>(serde_json::json!({
            "path": "notes.txt",
            "expectedVersion": "v1-test-token",
            "coordinateSystem": "byte",
            "edits": [{"startByte": 0, "endByte": 5, "text": "hello"}],
            "contentRef": "blob:v1:test"
        }))
        .is_err(),
        "both sources must still be rejected"
    );
    assert!(
        serde_json::from_value::<ApplyEditsArgs>(serde_json::json!({
            "path": "notes.txt",
            "expectedVersion": "v1-test-token",
            "coordinateSystem": "byte"
        }))
        .is_err(),
        "neither source must still be rejected"
    );
}
