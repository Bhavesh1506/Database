//! Typed values and the version 1 schema-directed row codec.
use crate::{Error, PAGE_SIZE, Result};

pub(crate) const MAX_ROW: usize = PAGE_SIZE - 20 - 8 - 16 - 12;
pub(crate) const MAX_COLUMNS: usize = 256;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColumnId(pub u16);
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum DataType {
    Integer = 1,
    Text = 2,
    Boolean = 3,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Value {
    Int(i64),
    String(String),
    Bool(bool),
    Null,
}
pub type Row = Vec<Value>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    id: ColumnId,
    pub name: String,
    pub data_type: DataType,
    pub nullable: bool,
}
impl Column {
    pub fn new(name: impl Into<String>, data_type: DataType, nullable: bool) -> Self {
        Self {
            id: ColumnId(0),
            name: name.into(),
            data_type,
            nullable,
        }
    }
    /// Schema construction assigns one-based IDs in declaration order.
    pub fn id(&self) -> ColumnId {
        self.id
    }
}

pub(crate) fn valid_name(name: &str) -> Result<()> {
    if name.trim().is_empty() || name.len() > 255 || name.contains('\0') {
        return Err(Error::InvalidSchema(
            "names require 1-255 UTF-8 bytes, nonblank and no NUL",
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schema {
    columns: Vec<Column>,
}
impl Schema {
    pub fn new(mut columns: Vec<Column>) -> Result<Self> {
        if columns.is_empty() || columns.len() > MAX_COLUMNS {
            return Err(Error::InvalidSchema("expected 1-256 columns"));
        }
        let mut names = std::collections::HashSet::new();
        for (i, c) in columns.iter_mut().enumerate() {
            valid_name(&c.name)?;
            if !names.insert(&c.name) {
                return Err(Error::InvalidSchema("duplicate column name"));
            }
            c.id = ColumnId((i + 1) as u16);
        }
        Ok(Self { columns })
    }
    pub fn columns(&self) -> &[Column] {
        &self.columns
    }

    pub fn encode(&self, row: &[Value]) -> Result<Vec<u8>> {
        if row.len() != self.columns.len() {
            return Err(Error::SchemaMismatch("column count"));
        }
        let mut out = vec![1];
        out.extend_from_slice(&(row.len() as u16).to_le_bytes());
        for (c, v) in self.columns.iter().zip(row) {
            let tag = c.data_type as u8;
            out.push(if v == &Value::Null { tag | 128 } else { tag });
            match (c.data_type, v) {
                (_, Value::Null) if c.nullable => {}
                (_, Value::Null) => return Err(Error::SchemaMismatch("NULL in required column")),
                (DataType::Integer, Value::Int(n)) => out.extend_from_slice(&n.to_le_bytes()),
                (DataType::Boolean, Value::Bool(b)) => out.push(u8::from(*b)),
                (DataType::Text, Value::String(s)) => {
                    if s.len() > MAX_ROW {
                        return Err(Error::RowTooLarge);
                    }
                    out.extend_from_slice(&(s.len() as u16).to_le_bytes());
                    out.extend_from_slice(s.as_bytes());
                }
                _ => return Err(Error::SchemaMismatch("column type")),
            }
            if out.len() > MAX_ROW {
                return Err(Error::RowTooLarge);
            }
        }
        Ok(out)
    }

    pub fn decode(&self, bytes: &[u8]) -> Result<Row> {
        if bytes.len() > MAX_ROW {
            return Err(Error::RowTooLarge);
        }
        let mut r = Reader(bytes);
        if r.byte()? != 1 {
            return Err(Error::Corrupt("row version"));
        }
        if usize::from(r.short()?) != self.columns.len() {
            return Err(Error::SchemaMismatch("column count"));
        }
        let mut values = Vec::with_capacity(self.columns.len());
        for c in &self.columns {
            let tag = r.byte()?;
            if tag & 127 != c.data_type as u8 {
                return Err(Error::SchemaMismatch("column type"));
            }
            let value = if tag & 128 != 0 {
                if !c.nullable {
                    return Err(Error::SchemaMismatch("NULL in required column"));
                }
                Value::Null
            } else {
                match c.data_type {
                    DataType::Integer => Value::Int(i64::from_le_bytes(r.fixed()?)),
                    DataType::Boolean => Value::Bool(r.boolean()?),
                    DataType::Text => {
                        let len = r.short()?;
                        Value::String(r.text(len.into())?.to_owned())
                    }
                }
            };
            values.push(value);
        }
        r.finish()?;
        Ok(values)
    }
}

/// A cursor over the remaining bytes. Every field consumes its exact width.
pub(crate) struct Reader<'a>(pub &'a [u8]);
impl<'a> Reader<'a> {
    pub fn fixed<const N: usize>(&mut self) -> Result<[u8; N]> {
        let (field, rest) = self
            .0
            .split_first_chunk::<N>()
            .ok_or(Error::Corrupt("truncated field"))?;
        self.0 = rest;
        Ok(*field)
    }
    pub fn byte(&mut self) -> Result<u8> {
        Ok(self.fixed::<1>()?[0])
    }
    pub fn short(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.fixed()?))
    }
    pub fn word(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.fixed()?))
    }
    pub fn boolean(&mut self) -> Result<bool> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Error::Corrupt("boolean")),
        }
    }
    pub fn text(&mut self, n: usize) -> Result<&'a str> {
        let (s, rest) = self
            .0
            .split_at_checked(n)
            .ok_or(Error::Corrupt("truncated string"))?;
        self.0 = rest;
        std::str::from_utf8(s).map_err(|_| Error::InvalidUtf8)
    }
    pub fn finish(self) -> Result<()> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(Error::Corrupt("trailing bytes"))
        }
    }
}
