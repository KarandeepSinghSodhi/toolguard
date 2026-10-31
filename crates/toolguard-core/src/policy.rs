use serde_json::Value;
use std::collections::VecDeque;
use std::sync::Mutex;

/// Policy configuration for guarding tool executions against loops and budget overruns.
#[derive(Debug, Clone)]
pub struct PolicyConfig {
    /// Maximum consecutive identical calls (same tool, same arguments) permitted before triggering a loop rejection.
    /// Default is 3. Set to 0 to disable loop checking.
    pub max_consecutive_identical_calls: usize,
    /// Maximum total tool calls allowed within this session/turn. Default is 50.
    pub max_calls_per_session: usize,
    /// Whether destructive tools must always run in strict coercion mode.
    pub enforce_strict_for_destructive: bool,
}

impl Default for PolicyConfig {
    fn default() -> Self {
        Self {
            max_consecutive_identical_calls: 3,
            max_calls_per_session: 50,
            enforce_strict_for_destructive: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct CallRecord {
    tool_name: String,
    arguments: Value,
}

/// Tracks runtime execution history to enforce safety policies.
pub struct PolicyEngine {
    config: PolicyConfig,
    history: Mutex<VecDeque<CallRecord>>,
    total_calls: Mutex<usize>,
}

impl Default for PolicyEngine {
    fn default() -> Self {
        Self::new(PolicyConfig::default())
    }
}

impl PolicyEngine {
    pub fn new(config: PolicyConfig) -> Self {
        Self {
            config,
            history: Mutex::new(VecDeque::new()),
            total_calls: Mutex::new(0),
        }
    }

    /// Evaluates if an upcoming call violates safety policy.
    /// Returns `Ok(())` if allowed, or `Err(String)` explaining the policy violation.
    pub fn check_call(&self, tool_name: &str, arguments: &Value) -> Result<(), String> {
        let mut total = self.total_calls.lock().unwrap();
        *total += 1;

        if self.config.max_calls_per_session > 0 && *total > self.config.max_calls_per_session {
            return Err(format!(
                "Session tool call budget exceeded (limit: {})",
                self.config.max_calls_per_session
            ));
        }

        if self.config.max_consecutive_identical_calls > 0 {
            let mut hist = self.history.lock().unwrap();
            let current_call = CallRecord {
                tool_name: tool_name.to_string(),
                arguments: arguments.clone(),
            };

            // Count identical consecutive calls at the end of the history
            let mut consecutive_count = 1; // current call counts as 1
            for prev in hist.iter().rev() {
                if prev == &current_call {
                    consecutive_count += 1;
                } else {
                    break;
                }
            }

            if consecutive_count >= self.config.max_consecutive_identical_calls {
                return Err(format!(
                    "Loop detected: identical tool call to `{tool_name}` repeated {} times consecutively with same arguments",
                    consecutive_count
                ));
            }

            hist.push_back(current_call);
            if hist.len() > 10 {
                hist.pop_front();
            }
        }

        Ok(())
    }

    /// Checks if destructive tool enforcement applies.
    pub fn should_enforce_strict_for_destructive(&self, is_destructive: bool) -> bool {
        self.config.enforce_strict_for_destructive && is_destructive
    }

    /// Resets policy tracking history and counters.
    pub fn reset(&self) {
        let mut hist = self.history.lock().unwrap();
        hist.clear();
        let mut total = self.total_calls.lock().unwrap();
        *total = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_loop_detection() {
        let policy = PolicyEngine::new(PolicyConfig {
            max_consecutive_identical_calls: 3,
            max_calls_per_session: 10,
            enforce_strict_for_destructive: true,
        });

        let args = json!({"query": "weather in tokyo"});
        assert!(policy.check_call("search", &args).is_ok());
        assert!(policy.check_call("search", &args).is_ok());
        // 3rd identical call triggers loop rejection
        let err = policy.check_call("search", &args).unwrap_err();
        assert!(err.contains("Loop detected"));
    }
}
