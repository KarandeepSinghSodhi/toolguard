use std::collections::HashMap;
use std::sync::RwLock;
use thiserror::Error;

use crate::types::ToolDefinition;
use crate::validator::{CompiledValidator, SchemaError};

#[derive(Error, Debug)]
pub enum RegistryError {
    #[error("Tool '{0}' is already registered")]
    AlreadyRegistered(String),
    #[error("Tool '{0}' not found in registry")]
    ToolNotFound(String),
    #[error("Schema compilation error for tool '{tool}': {source}")]
    Compilation {
        tool: String,
        #[source]
        source: SchemaError,
    },
}

pub struct RegisteredTool {
    pub definition: ToolDefinition,
    pub validator: CompiledValidator,
}

/// Thread-safe registry holding pre-compiled schemas for registered tools.
pub struct SchemaRegistry {
    tools: RwLock<HashMap<String, RegisteredTool>>,
}

impl Default for SchemaRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl SchemaRegistry {
    pub fn new() -> Self {
        Self {
            tools: RwLock::new(HashMap::new()),
        }
    }

    /// Registers a tool definition, pre-compiling its JSON Schema.
    pub fn register(&self, definition: ToolDefinition) -> Result<(), RegistryError> {
        let validator =
            CompiledValidator::compile(definition.input_schema.clone()).map_err(|source| {
                RegistryError::Compilation {
                    tool: definition.name.clone(),
                    source,
                }
            })?;

        let registered = RegisteredTool {
            definition: definition.clone(),
            validator,
        };

        let mut lock = self.tools.write().unwrap();
        lock.insert(definition.name, registered);
        Ok(())
    }

    /// Checks if a tool is registered.
    pub fn contains(&self, tool_name: &str) -> bool {
        let lock = self.tools.read().unwrap();
        lock.contains_key(tool_name)
    }

    /// Gets a cloned reference to the compiled validator for `tool_name`.
    pub fn get_validator(&self, tool_name: &str) -> Result<CompiledValidator, RegistryError> {
        let lock = self.tools.read().unwrap();
        lock.get(tool_name)
            .map(|t| t.validator.clone())
            .ok_or_else(|| RegistryError::ToolNotFound(tool_name.to_string()))
    }

    /// Gets the tool definition for `tool_name`.
    pub fn get_definition(&self, tool_name: &str) -> Result<ToolDefinition, RegistryError> {
        let lock = self.tools.read().unwrap();
        lock.get(tool_name)
            .map(|t| t.definition.clone())
            .ok_or_else(|| RegistryError::ToolNotFound(tool_name.to_string()))
    }

    /// Returns list of all registered tool names.
    pub fn list_tools(&self) -> Vec<String> {
        let lock = self.tools.read().unwrap();
        lock.keys().cloned().collect()
    }

    /// Clears all registered tools.
    pub fn clear(&self) {
        let mut lock = self.tools.write().unwrap();
        lock.clear();
    }
}
