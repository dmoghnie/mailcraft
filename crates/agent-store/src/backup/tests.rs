//! The backup envelope's tables survive being read and written again unchanged, so its checksum,
//! taken over the tables as written, holds when a backup is restored.
use super::format;

#[test]
fn a_number_read_and_written_again_is_unchanged() -> Result<(), Box<dyn std::error::Error>> {
    // A float serde_json's quick parsing reads a last digit off (found by the weekly fuzz run).
    let envelope = br#"{"format":"mailcraft-agent-store-v2","schema":1,"sha256":"fa6b98efc4a2a13ea5761a49349516e8853f194207ef79336b9b50968c1cb102","tables":{"agent_sessions":[{"weight":6.716666666666665e+46}]}}"#;
    let (schema, tables, checksum) = format::decode(envelope).ok_or("the envelope reads")?;
    let again = serde_json::to_vec(&serde_json::json!({"format":format::FORMAT,"schema":schema,"tables":tables,"sha256":checksum}))?;
    let (_, read_again, _) = format::decode(&again).ok_or("the envelope written again reads")?;
    assert_eq!(read_again, tables);
    assert_eq!(super::digest(&read_again)?, super::digest(&tables)?, "the checksum holds");
    Ok(())
}
