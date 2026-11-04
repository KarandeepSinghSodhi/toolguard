use serde_json::Value;
use std::collections::HashSet;
use strsim::damerau_levenshtein;

use crate::flags::CoercionFlag;
use crate::types::CoercionMode;

/// Policy configuration controlling what coercions are permitted.
#[derive(Debug, Clone)]
pub struct CoercionPolicy {
    /// Allow pruning unknown object properties if not defined in schema properties.
    pub prune_unknown_properties: bool,
    /// Allow case-insensitive enum normalization.
    pub normalize_enum_case: bool,
    /// Allow fuzzy matching enum typos with Levenshtein distance <= 1.
    pub fuzzy_match_enums: bool,
    /// Allow numeric string to number coercion.
    pub coerce_numeric_strings: bool,
    /// Allow "true"/"false" string to boolean coercion.
    pub coerce_boolean_strings: bool,
    /// Allow wrapping scalar to 1-element array when array is expected.
    pub wrap_scalar_to_array: bool,
    /// Allow converting primitive numbers/booleans to string when string is expected.
    pub coerce_primitives_to_string: bool,
}

impl Default for CoercionPolicy {
    fn default() -> Self {
        Self {
            prune_unknown_properties: true,
            normalize_enum_case: true,
            fuzzy_match_enums: true,
            coerce_numeric_strings: true,
            coerce_boolean_strings: true,
            wrap_scalar_to_array: true,
            coerce_primitives_to_string: true,
        }
    }
}

/// The Coercer applies schema-guided, non-destructive transformations to tool arguments.
pub struct Coercer {
    policy: CoercionPolicy,
}

impl Default for Coercer {
    fn default() -> Self {
        Self::new(CoercionPolicy::default())
    }
}

impl Coercer {
    pub fn new(policy: CoercionPolicy) -> Self {
        Self { policy }
    }

    /// Evaluates and potentially mutates `args` according to the provided JSON Schema and `mode`.
    pub fn coerce(
        &self,
        schema: &Value,
        args: &Value,
        mode: CoercionMode,
    ) -> (Value, Vec<CoercionFlag>) {
        if mode == CoercionMode::Strict {
            return (args.clone(), Vec::new());
        }

        let mut flags = Vec::new();
        let coerced_val = self.coerce_value(schema, args, "", &mut flags);

        match mode {
            CoercionMode::Lenient => (coerced_val, flags),
            CoercionMode::ReportOnly => (args.clone(), flags),
            CoercionMode::Strict => (args.clone(), Vec::new()),
        }
    }

    fn coerce_value(
        &self,
        schema: &Value,
        val: &Value,
        path: &str,
        flags: &mut Vec<CoercionFlag>,
    ) -> Value {
        // Check enum constraints first
        if let Some(enum_vals) = schema.get("enum").and_then(|e| e.as_array()) {
            if let Some(coerced_enum) = self.coerce_enum(enum_vals, val, path, flags) {
                return coerced_enum;
            }
        }

        // Support anyOf / oneOf schema unions
        if let Some(union_schemas) = schema
            .get("anyOf")
            .or_else(|| schema.get("oneOf"))
            .and_then(|u| u.as_array())
        {
            for sub_schema in union_schemas {
                let candidate = self.coerce_value(sub_schema, val, path, flags);
                if &candidate != val {
                    return candidate;
                }
            }
        }

        let expected_type = schema.get("type");

        match expected_type {
            Some(Value::String(typ)) => {
                self.coerce_single_type(typ.as_str(), schema, val, path, flags)
            }
            Some(Value::Array(types)) => {
                // If type is a union like ["string", "null"] or ["number", "string"]
                for t in types {
                    if let Some(typ_str) = t.as_str() {
                        let candidate = self.coerce_single_type(typ_str, schema, val, path, flags);
                        if &candidate != val {
                            return candidate;
                        }
                    }
                }
                val.clone()
            }
            None => {
                // If no top-level "type" declared, check if it defines "properties" (implying object)
                if schema.get("properties").is_some() && val.is_object() {
                    self.coerce_object(schema, val, path, flags)
                } else {
                    val.clone()
                }
            }
            _ => val.clone(),
        }
    }

    fn coerce_single_type(
        &self,
        typ: &str,
        schema: &Value,
        val: &Value,
        path: &str,
        flags: &mut Vec<CoercionFlag>,
    ) -> Value {
        match typ {
            "integer" => {
                if let Value::String(s) = val {
                    if self.policy.coerce_numeric_strings {
                        let trimmed = s.trim();
                        if let Ok(parsed) = trimmed.parse::<i64>() {
                            flags.push(CoercionFlag::StringToInteger {
                                path: path.to_string(),
                                original: s.clone(),
                                coerced: parsed,
                            });
                            return Value::Number(parsed.into());
                        }
                    }
                }
                val.clone()
            }
            "number" => {
                if let Value::String(s) = val {
                    if self.policy.coerce_numeric_strings {
                        let trimmed = s.trim();
                        // Parse as integer first if possible to maintain exactness
                        if let Ok(parsed_int) = trimmed.parse::<i64>() {
                            flags.push(CoercionFlag::StringToInteger {
                                path: path.to_string(),
                                original: s.clone(),
                                coerced: parsed_int,
                            });
                            return Value::Number(parsed_int.into());
                        } else if let Ok(parsed_float) = trimmed.parse::<f64>() {
                            if parsed_float.is_finite() {
                                if let Some(num) = serde_json::Number::from_f64(parsed_float) {
                                    flags.push(CoercionFlag::StringToFloat {
                                        path: path.to_string(),
                                        original: s.clone(),
                                        coerced: parsed_float,
                                    });
                                    return Value::Number(num);
                                }
                            }
                        }
                    }
                }
                val.clone()
            }
            "boolean" => {
                if let Value::String(s) = val {
                    if self.policy.coerce_boolean_strings {
                        let lower = s.trim().to_ascii_lowercase();
                        if lower == "true" {
                            flags.push(CoercionFlag::StringToBoolean {
                                path: path.to_string(),
                                original: s.clone(),
                                coerced: true,
                            });
                            return Value::Bool(true);
                        } else if lower == "false" {
                            flags.push(CoercionFlag::StringToBoolean {
                                path: path.to_string(),
                                original: s.clone(),
                                coerced: false,
                            });
                            return Value::Bool(false);
                        }
                    }
                }
                val.clone()
            }
            "string" => {
                if self.policy.coerce_primitives_to_string {
                    match val {
                        Value::Number(n) => {
                            let coerced = n.to_string();
                            flags.push(CoercionFlag::PrimitiveToString {
                                path: path.to_string(),
                                original: n.to_string(),
                                coerced: coerced.clone(),
                            });
                            return Value::String(coerced);
                        }
                        Value::Bool(b) => {
                            let coerced = b.to_string();
                            flags.push(CoercionFlag::PrimitiveToString {
                                path: path.to_string(),
                                original: b.to_string(),
                                coerced: coerced.clone(),
                            });
                            return Value::String(coerced);
                        }
                        _ => {}
                    }
                }
                val.clone()
            }
            "array" => {
                if val.is_array() {
                    // Recurse into array elements if items schema is present
                    if let Some(items_schema) = schema.get("items") {
                        let arr = val.as_array().unwrap();
                        let coerced_arr: Vec<Value> = arr
                            .iter()
                            .enumerate()
                            .map(|(idx, item)| {
                                let item_path = if path.is_empty() {
                                    format!("[{idx}]")
                                } else {
                                    format!("{path}[{idx}]")
                                };
                                self.coerce_value(items_schema, item, &item_path, flags)
                            })
                            .collect();
                        return Value::Array(coerced_arr);
                    }
                    val.clone()
                } else if !val.is_null() && self.policy.wrap_scalar_to_array {
                    // Scalar provided where array expected: wrap in single-element array
                    flags.push(CoercionFlag::WrappedScalarInArray {
                        path: path.to_string(),
                    });
                    let item_path = if path.is_empty() {
                        "[0]".to_string()
                    } else {
                        format!("{path}[0]")
                    };
                    let coerced_item = if let Some(items_schema) = schema.get("items") {
                        self.coerce_value(items_schema, val, &item_path, flags)
                    } else {
                        val.clone()
                    };
                    Value::Array(vec![coerced_item])
                } else {
                    val.clone()
                }
            }
            "object" => self.coerce_object(schema, val, path, flags),
            _ => val.clone(),
        }
    }

    fn coerce_object(
        &self,
        schema: &Value,
        val: &Value,
        path: &str,
        flags: &mut Vec<CoercionFlag>,
    ) -> Value {
        let Some(obj) = val.as_object() else {
            return val.clone();
        };

        let properties = schema.get("properties").and_then(|p| p.as_object());
        let additional_props_disallowed = schema
            .get("additionalProperties")
            .and_then(|ap| ap.as_bool())
            == Some(false);

        let allowed_keys: HashSet<&str> = properties
            .map(|p| p.keys().map(|k| k.as_str()).collect())
            .unwrap_or_default();

        let mut coerced_map = serde_json::Map::new();

        for (k, v) in obj {
            let child_path = if path.is_empty() {
                k.clone()
            } else {
                format!("{path}.{k}")
            };

            if let Some(prop_schema) = properties.and_then(|p| p.get(k)) {
                let coerced_child = self.coerce_value(prop_schema, v, &child_path, flags);
                coerced_map.insert(k.clone(), coerced_child);
            } else if additional_props_disallowed && self.policy.prune_unknown_properties {
                // Prune unexpected key and log flag
                flags.push(CoercionFlag::PrunedUnknownProperty {
                    path: child_path.clone(),
                    key: k.clone(),
                });
            } else if !allowed_keys.contains(k.as_str())
                && self.policy.prune_unknown_properties
                && properties.is_some()
            {
                // Unknown property in an object with defined properties: prune if policy allows
                flags.push(CoercionFlag::PrunedUnknownProperty {
                    path: child_path.clone(),
                    key: k.clone(),
                });
            } else {
                coerced_map.insert(k.clone(), v.clone());
            }
        }

        // Inject schema defaults for properties that were omitted by the model
        if let Some(props) = properties {
            for (k, prop_schema) in props {
                if !coerced_map.contains_key(k) {
                    if let Some(default_val) = prop_schema.get("default") {
                        let child_path = if path.is_empty() {
                            k.clone()
                        } else {
                            format!("{path}.{k}")
                        };
                        flags.push(CoercionFlag::InjectedDefaultValue {
                            path: child_path,
                            key: k.clone(),
                            default_value: default_val.clone(),
                        });
                        coerced_map.insert(k.clone(), default_val.clone());
                    }
                }
            }
        }

        Value::Object(coerced_map)
    }

    fn coerce_enum(
        &self,
        enum_vals: &[Value],
        val: &Value,
        path: &str,
        flags: &mut Vec<CoercionFlag>,
    ) -> Option<Value> {
        let Value::String(s) = val else {
            return None;
        };

        let str_options: Vec<&str> = enum_vals.iter().filter_map(|v| v.as_str()).collect();
        if str_options.is_empty() {
            return None;
        }

        // 1. Exact match already satisfied: no coercion
        if str_options.iter().any(|opt| *opt == s) {
            return Some(val.clone());
        }

        // 2. Case-insensitive matching
        if self.policy.normalize_enum_case {
            let case_matches: Vec<&&str> = str_options
                .iter()
                .filter(|opt| opt.eq_ignore_ascii_case(s.trim()))
                .collect();

            if case_matches.len() == 1 {
                let matched = (*case_matches[0]).to_string();
                flags.push(CoercionFlag::EnumCaseNormalized {
                    path: path.to_string(),
                    original: s.clone(),
                    matched: matched.clone(),
                });
                return Some(Value::String(matched));
            }
        }

        // 3. Fuzzy matching with Damerau-Levenshtein distance <= 1 (case-insensitive)
        if self.policy.fuzzy_match_enums {
            let trimmed = s.trim().to_ascii_lowercase();
            let mut close_matches: Vec<(&str, usize)> = str_options
                .iter()
                .map(|opt| {
                    (
                        *opt,
                        damerau_levenshtein(&trimmed, &opt.to_ascii_lowercase()),
                    )
                })
                .filter(|(_, dist)| *dist <= 1)
                .collect();

            close_matches.sort_by_key(|(_, dist)| *dist);

            if close_matches.len() == 1 {
                let (matched, distance) = close_matches[0];
                flags.push(CoercionFlag::EnumFuzzyMatched {
                    path: path.to_string(),
                    original: s.clone(),
                    matched: matched.to_string(),
                    distance,
                });
                return Some(Value::String(matched.to_string()));
            }
        }

        None
    }
}
