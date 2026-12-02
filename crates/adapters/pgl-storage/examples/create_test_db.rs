use rusqlite::Connection;
use std::fs;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let schema = fs::read_to_string("migrations/001_initial_schema.sql")?;
    let conn = Connection::open("test_cache.db")?;
    conn.execute_batch(&schema)?;
    println!("Banco de teste criado: test_cache.db");
    Ok(())
}
