//! The small part of the registry this crate needs, behind a trait so the attach logic can be
//! tested without touching a real machine.

use serde::{Deserialize, Serialize};
use std::io;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Value {
    Str(String),
    List(Vec<String>),
    Dword(u32),
}

/// Keys are paths below `HKEY_LOCAL_MACHINE`.
pub trait Registry {
    fn subkeys(&self, key: &str) -> Vec<String>;
    fn exists(&self, key: &str) -> bool;
    fn get(&self, key: &str, name: &str) -> Option<Value>;
    fn set(&self, key: &str, name: &str, value: &Value) -> io::Result<()>;
    /// Succeeds when the value is already absent.
    fn delete_value(&self, key: &str, name: &str) -> io::Result<()>;
    fn create_key(&self, key: &str) -> io::Result<()>;
    /// Deletes the key and everything below it. Succeeds when it is already absent.
    fn delete_key(&self, key: &str) -> io::Result<()>;

    fn get_str(&self, key: &str, name: &str) -> Option<String> {
        match self.get(key, name) {
            Some(Value::Str(s)) => Some(s),
            _ => None,
        }
    }

    fn get_dword(&self, key: &str, name: &str) -> Option<u32> {
        match self.get(key, name) {
            Some(Value::Dword(d)) => Some(d),
            _ => None,
        }
    }
}
