use super::*;

// Schema-only mirrors of ApplyEditsArgs with one source fully expanded.
// The derived schema for the flattened source enum emits partial anyOf
// branches (edits/contentRef only), which drops the common fields for
// connectors that project only the top-level branches.
#[allow(dead_code)]
#[derive(schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
struct ApplyEditsInlineSchemaArgs {
    #[serde(flatten)]
    common: CommonToolArgs,
    path: String,
    #[schemars(length(min = 1))]
    expected_version: String,
    coordinate_system: chatcmd_runtime::EditCoordinateSystem,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    column_encoding: Option<chatcmd_runtime::EditColumnEncoding>,
    #[schemars(length(min = 1))]
    edits: Vec<ApplyEditItemArgs>,
    #[serde(
        default,
        rename = "contentRef",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(rename = "contentRef")]
    content_ref: Option<ForbiddenContentSourceValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dry_run: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    preserve_line_endings: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    preserve_bom: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    budget: Option<chatcmd_runtime::ApplyEditsBudget>,
}

#[allow(dead_code)]
#[derive(schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
struct ApplyEditsReferenceSchemaArgs {
    #[serde(flatten)]
    common: CommonToolArgs,
    path: String,
    #[schemars(length(min = 1))]
    expected_version: String,
    coordinate_system: chatcmd_runtime::EditCoordinateSystem,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    column_encoding: Option<chatcmd_runtime::EditColumnEncoding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    edits: Option<ForbiddenContentSourceValue>,
    #[serde(rename = "contentRef")]
    #[schemars(rename = "contentRef")]
    content_ref: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dry_run: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    preserve_line_endings: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    preserve_bom: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    budget: Option<chatcmd_runtime::ApplyEditsBudget>,
}

// Advertised schema only; serde validation, serialization, and approval
// inputs above are unchanged. Top-level properties keep the common fields
// for ordinary readers, and each anyOf branch is a complete object schema
// (all common fields plus its own source) so branch-only projectors such
// as live TypeScript generators retain path/expectedVersion/
// coordinateSystem and the task/turn fields.
impl schemars::JsonSchema for ApplyEditsArgs {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("ApplyEditsArgs")
    }

    fn schema_id() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed(APPLY_EDITS_SCHEMA_ID)
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let inline =
            <ApplyEditsInlineSchemaArgs as schemars::JsonSchema>::json_schema(generator).to_value();
        let reference =
            <ApplyEditsReferenceSchemaArgs as schemars::JsonSchema>::json_schema(generator)
                .to_value();

        let mut properties = serde_json::Map::new();
        if let Some(inline_properties) = inline.get("properties").and_then(Value::as_object) {
            properties.extend(
                inline_properties
                    .iter()
                    .map(|(name, schema)| (name.clone(), schema.clone())),
            );
        }
        if let Some(content_ref) = reference.pointer("/properties/contentRef") {
            properties.insert("contentRef".to_owned(), content_ref.clone());
        }

        let required = inline
            .get("required")
            .and_then(Value::as_array)
            .map(|fields| {
                fields
                    .iter()
                    .filter(|field| field.as_str() != Some("edits"))
                    .cloned()
                    .collect::<Vec<Value>>()
            })
            .unwrap_or_default();

        serde_json::json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "anyOf": [inline, reference],
        })
        .try_into()
        .expect("fs_apply_edits advertised schema must be an object")
    }
}
