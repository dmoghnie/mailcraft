//! A language model's answer to a script's question asked with a JSON Schema
//! (`ask(question, text, schema)`): the input up to its first NUL is the schema, as JSON, and the
//! rest the answer. Whatever either says, the schema is checked and the answer read and checked
//! against it without a panic.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let (schema, answer) = match data.iter().position(|b| *b == 0) {
        Some(at) => (data.get(..at).unwrap_or_default(), data.get(at + 1..).unwrap_or_default()),
        None => (data, &[][..]),
    };
    let Ok(schema) = serde_json::from_slice::<serde_json::Value>(schema) else { return };
    let Ok(answer) = std::str::from_utf8(answer) else { return };
    let _ = mailcraft_engine::script_answer_against(&schema, answer);
});
