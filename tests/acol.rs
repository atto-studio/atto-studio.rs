//! Unit tests for the bounded ACOL v1 reader and the `functions`
//! table adapter. The encoder below mirrors `atto-index`'s
//! `columnar.rs` `finish`: column-major payloads, first-seen
//! dictionaries, SHA-256 per row group.

use atto_studio::acol::{functions_to_index_report, parse_acol, AcolCell, AcolTable};
use atto_studio::integrations::IntegrationError;
use sha2::{Digest, Sha256};

fn push_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn push_i64(out: &mut Vec<u8>, v: i64) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// Encode a `functions` table with the given rows as
/// `(key, owner, line)` triples; other columns get fixed values.
fn encode_functions(rows: &[(&str, &str, i64)]) -> Vec<u8> {
    let columns: &[(&str, u8)] = &[
        ("unit_id", 1),
        ("key", 0),
        ("qname", 0),
        ("arity", 1),
        ("owner", 0),
        ("ret", 0),
        ("suspends", 1),
        ("line", 1),
        ("col", 1),
        ("end_line", 1),
        ("coverage", 0),
    ];
    // Cell values per row, in column order.
    let cells: Vec<Vec<AcolCell>> = rows
        .iter()
        .map(|(key, owner, line)| {
            vec![
                AcolCell::Int(1),
                AcolCell::Str((*key).to_string()),
                AcolCell::Str((*key).to_string()),
                AcolCell::Int(0),
                AcolCell::Str((*owner).to_string()),
                AcolCell::Str("int".to_string()),
                AcolCell::Int(0),
                AcolCell::Int(*line),
                AcolCell::Int(3),
                AcolCell::Int(*line + 1),
                AcolCell::Str("full".to_string()),
            ]
        })
        .collect();
    let mut out = Vec::new();
    out.extend_from_slice(b"ACOL");
    push_u16(&mut out, 1);
    push_u32(&mut out, 1024);
    push_u16(&mut out, columns.len() as u16);
    push_u32(&mut out, 1);
    let mut dicts: Vec<Vec<String>> = Vec::new();
    for (ci, (name, ty)) in columns.iter().enumerate() {
        push_u16(&mut out, name.len() as u16);
        out.extend_from_slice(name.as_bytes());
        out.push(*ty);
        let mut dict: Vec<String> = Vec::new();
        if *ty == 0 {
            for row in &cells {
                if let AcolCell::Str(s) = &row[ci] {
                    if !dict.contains(s) {
                        dict.push(s.clone());
                    }
                }
            }
        }
        push_u32(&mut out, dict.len() as u32);
        for entry in &dict {
            push_u32(&mut out, entry.len() as u32);
            out.extend_from_slice(entry.as_bytes());
        }
        dicts.push(dict);
    }
    let mut payload = Vec::new();
    for (ci, (_, ty)) in columns.iter().enumerate() {
        for row in &cells {
            match (ty, &row[ci]) {
                (0, AcolCell::Str(s)) => {
                    let code = dicts[ci].iter().position(|d| d == s).unwrap() as u32;
                    push_u32(&mut payload, code);
                }
                (1, AcolCell::Int(v)) => push_i64(&mut payload, *v),
                _ => panic!("bad cell"),
            }
        }
    }
    push_u32(&mut out, cells.len() as u32);
    out.extend_from_slice(Sha256::digest(&payload).as_slice());
    out.extend_from_slice(&payload);
    out
}

#[test]
fn parses_column_major_functions_and_adapts() {
    let bytes = encode_functions(&[
        ("src/actors.atto::boost/1", "top", 10),
        ("src/actors.atto::Counter.receive/1", "actor:Counter", 3),
    ]);
    let table = parse_acol(&bytes).unwrap();
    assert_eq!(table.columns.len(), 11);
    assert_eq!(table.rows.len(), 2);
    let report = functions_to_index_report(&table).unwrap();
    assert_eq!(report.schema_version, 1);
    assert_eq!(report.symbols.len(), 2);
    assert_eq!(report.symbols[0].id, "src/actors.atto::boost/1");
    assert_eq!(report.symbols[0].kind, "fnc");
    assert_eq!(report.symbols[0].path, "src/actors.atto");
    assert_eq!(report.symbols[0].line, 10);
    assert_eq!(report.symbols[1].kind, "actor");
    assert_eq!(report.symbols[1].line, 3);
}

#[test]
fn rejects_bad_magic_truncation_and_checksum() {
    let mut bad = encode_functions(&[("src/a.atto::main/0", "top", 1)]);
    bad[0] = b'X';
    assert_eq!(parse_acol(&bad), Err(IntegrationError::Malformed));

    let good = encode_functions(&[("src/a.atto::main/0", "top", 1)]);
    assert_eq!(
        parse_acol(&good[..good.len() - 1]),
        Err(IntegrationError::Malformed)
    );
    let mut corrupt = good.clone();
    let last = corrupt.len() - 1;
    corrupt[last] ^= 0xff;
    assert_eq!(parse_acol(&corrupt), Err(IntegrationError::Malformed));
}

#[test]
fn rejects_unsupported_version() {
    let mut bytes = encode_functions(&[("src/a.atto::main/0", "top", 1)]);
    bytes[4] = 2;
    bytes[5] = 0;
    assert_eq!(
        parse_acol(&bytes),
        Err(IntegrationError::UnsupportedVersion {
            found: 2,
            supported: 1
        })
    );
}

#[test]
fn adapter_rejects_duplicates_and_missing_columns() {
    let bytes = encode_functions(&[
        ("src/a.atto::main/0", "top", 1),
        ("src/a.atto::main/0", "top", 2),
    ]);
    let table = parse_acol(&bytes).unwrap();
    assert_eq!(
        functions_to_index_report(&table),
        Err(IntegrationError::DuplicateId)
    );

    let empty = AcolTable {
        columns: Vec::new(),
        rows: Vec::new(),
    };
    assert_eq!(
        functions_to_index_report(&empty),
        Err(IntegrationError::Malformed)
    );
}
