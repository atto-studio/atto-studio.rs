//! Bounded reader for the `atto-index` ACOL v1 columnar format.
//!
//! This is the real wire format `atto-index columnar export` writes
//! (see `atto-lang/atto-index.rs`, `src/columnar.rs`): magic `ACOL`,
//! version u16, row-group size, column definitions with dictionary
//! encoding, then per row group a row count, a SHA-256 of the payload,
//! and the payload itself. Parsing fails closed: size, column, row,
//! row-group, dictionary and string bounds are enforced, checksums are
//! verified, and truncated or corrupt input is an error, never a
//! partial table. [`functions_to_index_report`] adapts a decoded
//! `functions` table into the studio's [`IndexReport`] contract.

use crate::integrations::{IndexReport, IndexSymbol, IntegrationError};
use sha2::{Digest, Sha256};

/// Maximum ACOL file size accepted (256 MiB, matching upstream).
pub const MAX_FILE_BYTES: usize = 256 * 1024 * 1024;
/// Maximum columns in one table.
pub const MAX_COLUMNS: usize = 64;
/// Maximum rows in one table.
pub const MAX_ROWS: usize = 1_000_000;
/// Maximum row groups in one file.
pub const MAX_ROW_GROUPS: usize = 4096;
/// Maximum dictionary entries per column.
pub const MAX_DICT: usize = 65_536;
/// Maximum string length in bytes.
pub const MAX_STRING: usize = 1 << 20;

/// Column type codes from the ACOL v1 spec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcolType {
    /// Dictionary-encoded string.
    DictString,
    /// Signed 64-bit integer.
    I64,
    /// 32-bit float.
    F32,
}

/// One decoded cell.
#[derive(Debug, Clone, PartialEq)]
pub enum AcolCell {
    /// Dictionary string.
    Str(String),
    /// Integer.
    Int(i64),
    /// Float.
    Float(f32),
}

/// One column definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcolColumn {
    /// Column name.
    pub name: String,
    /// Column type.
    pub ty: AcolType,
}

/// A decoded ACOL table.
#[derive(Debug, Clone, PartialEq)]
pub struct AcolTable {
    /// Column definitions, in file order.
    pub columns: Vec<AcolColumn>,
    /// Rows, each with one cell per column.
    pub rows: Vec<Vec<AcolCell>>,
}

impl AcolTable {
    /// Find a column by name.
    #[must_use]
    pub fn column_index(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|c| c.name == name)
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], IntegrationError> {
        let end = self.pos.checked_add(n).ok_or(IntegrationError::Malformed)?;
        if end > self.bytes.len() {
            return Err(IntegrationError::Malformed);
        }
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn u16(&mut self) -> Result<u16, IntegrationError> {
        let bytes = self.take(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&mut self) -> Result<u32, IntegrationError> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn i64(&mut self) -> Result<i64, IntegrationError> {
        let bytes = self.take(8)?;
        Ok(i64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]))
    }

    fn f32(&mut self) -> Result<f32, IntegrationError> {
        let bytes = self.take(4)?;
        Ok(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn string(&mut self) -> Result<String, IntegrationError> {
        let len = self.u32()? as usize;
        if len > MAX_STRING {
            return Err(IntegrationError::TooLarge);
        }
        let bytes = self.take(len)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| IntegrationError::Malformed)
    }
}

/// Decode one ACOL v1 file, verifying every row-group checksum.
pub fn parse_acol(bytes: &[u8]) -> Result<AcolTable, IntegrationError> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(IntegrationError::TooLarge);
    }
    let mut reader = Reader { bytes, pos: 0 };
    if reader.take(4)? != b"ACOL" {
        return Err(IntegrationError::Malformed);
    }
    let version = reader.u16()?;
    if version != 1 {
        return Err(IntegrationError::UnsupportedVersion {
            found: version as u32,
            supported: 1,
        });
    }
    let row_group_size = reader.u32()? as usize;
    if row_group_size == 0 || row_group_size > MAX_ROWS {
        return Err(IntegrationError::Malformed);
    }
    let num_columns = reader.u16()? as usize;
    if num_columns == 0 || num_columns > MAX_COLUMNS {
        return Err(IntegrationError::Malformed);
    }
    let num_groups = reader.u32()? as usize;
    if num_groups > MAX_ROW_GROUPS {
        return Err(IntegrationError::TooLarge);
    }
    let mut columns = Vec::with_capacity(num_columns);
    let mut dicts: Vec<Vec<String>> = Vec::with_capacity(num_columns);
    for _ in 0..num_columns {
        let name_len = reader.u16()? as usize;
        if name_len == 0 || name_len > 256 {
            return Err(IntegrationError::Malformed);
        }
        let name = String::from_utf8(reader.take(name_len)?.to_vec())
            .map_err(|_| IntegrationError::Malformed)?;
        if columns.iter().any(|c: &AcolColumn| c.name == name) {
            return Err(IntegrationError::Malformed);
        }
        let ty = match reader.take(1)?[0] {
            0 => AcolType::DictString,
            1 => AcolType::I64,
            2 => AcolType::F32,
            _ => return Err(IntegrationError::Malformed),
        };
        let dict_count = reader.u32()? as usize;
        if dict_count > MAX_DICT {
            return Err(IntegrationError::TooLarge);
        }
        let mut dict = Vec::with_capacity(dict_count);
        for _ in 0..dict_count {
            dict.push(reader.string()?);
        }
        columns.push(AcolColumn { name, ty });
        dicts.push(dict);
    }
    let mut rows: Vec<Vec<AcolCell>> = Vec::new();
    for _ in 0..num_groups {
        let row_count = reader.u32()? as usize;
        if row_count == 0 || row_count > row_group_size || rows.len() + row_count > MAX_ROWS {
            return Err(IntegrationError::TooLarge);
        }
        let expected = reader.take(32)?;
        // Payload is column-major: all values of column 0, then
        // column 1, and so on. Its length is exact per column type.
        let mut payload_len = 0usize;
        for column in &columns {
            let cell_bytes = match column.ty {
                AcolType::DictString | AcolType::F32 => 4,
                AcolType::I64 => 8,
            };
            payload_len = payload_len
                .checked_add(
                    row_count
                        .checked_mul(cell_bytes)
                        .ok_or(IntegrationError::Malformed)?,
                )
                .ok_or(IntegrationError::Malformed)?;
        }
        let payload = reader.take(payload_len)?;
        if Sha256::digest(payload).as_slice() != expected {
            return Err(IntegrationError::Malformed);
        }
        let mut payload_reader = Reader {
            bytes: payload,
            pos: 0,
        };
        let mut col_values: Vec<Vec<AcolCell>> = Vec::with_capacity(num_columns);
        for (ci, column) in columns.iter().enumerate() {
            let mut values = Vec::with_capacity(row_count);
            for _ in 0..row_count {
                let cell = match column.ty {
                    AcolType::DictString => {
                        let code = payload_reader.u32()? as usize;
                        let value = dicts[ci]
                            .get(code)
                            .ok_or(IntegrationError::Malformed)?
                            .clone();
                        AcolCell::Str(value)
                    }
                    AcolType::I64 => AcolCell::Int(payload_reader.i64()?),
                    AcolType::F32 => {
                        let value = payload_reader.f32()?;
                        if !value.is_finite() {
                            return Err(IntegrationError::Malformed);
                        }
                        AcolCell::Float(value)
                    }
                };
                values.push(cell);
            }
            col_values.push(values);
        }
        if payload_reader.pos != payload.len() {
            return Err(IntegrationError::Malformed);
        }
        for ri in 0..row_count {
            rows.push(col_values.iter().map(|c| c[ri].clone()).collect());
        }
    }
    if reader.pos != bytes.len() {
        return Err(IntegrationError::Malformed);
    }
    Ok(AcolTable { columns, rows })
}

/// Read and decode one ACOL file, enforcing the size bound first.
pub fn parse_acol_file(path: &std::path::Path) -> Result<AcolTable, IntegrationError> {
    let metadata = std::fs::metadata(path).map_err(|_| IntegrationError::Malformed)?;
    if metadata.len() > MAX_FILE_BYTES as u64 {
        return Err(IntegrationError::TooLarge);
    }
    let bytes = std::fs::read(path).map_err(|_| IntegrationError::Malformed)?;
    parse_acol(&bytes)
}

fn cell_str(row: &[AcolCell], index: usize) -> Result<&str, IntegrationError> {
    match row.get(index) {
        Some(AcolCell::Str(value)) => Ok(value),
        _ => Err(IntegrationError::Malformed),
    }
}

fn cell_int(row: &[AcolCell], index: usize) -> Result<i64, IntegrationError> {
    match row.get(index) {
        Some(AcolCell::Int(value)) => Ok(*value),
        _ => Err(IntegrationError::Malformed),
    }
}

/// Adapt a decoded `functions` table into an [`IndexReport`].
///
/// The real `functions` table carries `key` (e.g.
/// `src/actors.atto::boost/1`), `qname`, `owner` (`top` or
/// `actor:Name`), `ret`, `line` and `col`. The studio symbol id is
/// the `key`; the path is the key prefix before `::`; the kind is
/// `actor` when the owner is an actor, otherwise `fnc`.
pub fn functions_to_index_report(table: &AcolTable) -> Result<IndexReport, IntegrationError> {
    let key = table
        .column_index("key")
        .ok_or(IntegrationError::Malformed)?;
    let owner = table
        .column_index("owner")
        .ok_or(IntegrationError::Malformed)?;
    let line = table
        .column_index("line")
        .ok_or(IntegrationError::Malformed)?;
    if table.rows.len() > crate::integrations::MAX_ENTRIES {
        return Err(IntegrationError::TooLarge);
    }
    let mut symbols = Vec::with_capacity(table.rows.len());
    let mut seen = std::collections::BTreeSet::new();
    for row in &table.rows {
        let id = cell_str(row, key)?.to_string();
        if id.is_empty() || id.len() > 128 {
            return Err(IntegrationError::Malformed);
        }
        let path = id
            .split_once("::")
            .map(|(prefix, _)| prefix.to_string())
            .unwrap_or_default();
        if path.is_empty() {
            return Err(IntegrationError::Malformed);
        }
        let kind = if cell_str(row, owner)?.starts_with("actor:") {
            "actor"
        } else {
            "fnc"
        }
        .to_string();
        let line_value = cell_int(row, line)?;
        if line_value <= 0 {
            return Err(IntegrationError::Malformed);
        }
        if !seen.insert(id.clone()) {
            return Err(IntegrationError::DuplicateId);
        }
        symbols.push(IndexSymbol {
            id,
            kind,
            path,
            line: line_value as usize,
        });
    }
    Ok(IndexReport {
        schema_version: 1,
        symbols,
    })
}
