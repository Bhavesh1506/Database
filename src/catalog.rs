//! Each table descriptor occupies its own page. Its page number is its table ID.
use crate::{
    Column, DataType, Error, PAGE_SIZE, Result, Schema,
    row::{MAX_COLUMNS, Reader, valid_name},
};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TableId(pub u32);

#[derive(Debug, Clone)]
pub struct Table {
    pub id: TableId,
    pub name: String,
    pub schema: Schema,
}

impl Table {
    pub(crate) fn encode(&self) -> Result<Vec<u8>> {
        valid_name(&self.name)?;
        let mut out = b"TAB1".to_vec();
        out.extend_from_slice(&self.id.0.to_le_bytes());
        out.push(self.name.len() as u8);
        out.extend_from_slice(self.name.as_bytes());
        out.extend_from_slice(&(self.schema.columns().len() as u16).to_le_bytes());
        for c in self.schema.columns() {
            out.extend_from_slice(&c.id().0.to_le_bytes());
            out.extend_from_slice(&[c.data_type as u8, u8::from(c.nullable), c.name.len() as u8]);
            out.extend_from_slice(c.name.as_bytes());
            if out.len() > PAGE_SIZE - 24 {
                return Err(Error::InvalidSchema("descriptor exceeds one page"));
            }
        }
        Ok(out)
    }
    pub(crate) fn decode(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader(bytes);
        if &r.fixed::<4>()? != b"TAB1" {
            return Err(Error::Corrupt("catalog magic"));
        }
        let id = TableId(r.word()?);
        let len = r.byte()?;
        let name = r.text(len.into())?.to_owned();
        valid_name(&name)?;
        let count = r.short()?;
        if usize::from(count) > MAX_COLUMNS {
            return Err(Error::Corrupt("column count"));
        }
        let mut columns = Vec::new();
        for ordinal in 1..=count {
            if r.short()? != ordinal {
                return Err(Error::Corrupt("column ID"));
            }
            let ty = match r.byte()? {
                1 => DataType::Integer,
                2 => DataType::Text,
                3 => DataType::Boolean,
                _ => return Err(Error::Corrupt("column type")),
            };
            let nullable = r.boolean()?;
            let len = r.byte()?;
            columns.push(Column::new(r.text(len.into())?, ty, nullable));
        }
        r.finish()?;
        Ok(Self {
            id,
            name,
            schema: Schema::new(columns)?,
        })
    }
}
