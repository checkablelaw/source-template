//! The program boundary carries the reader's claims, never trusted package entries.
use crate::json::{Value, object};
use crate::record::*;

/// Print this one line on stdout in response to `records`.
pub fn records_json(rows: &[Record]) -> String {
    Value::Array(rows.iter().map(Field::encode).collect()).line()
}

pub(crate) fn records(value: &Value) -> Option<Vec<Record>> {
    Vec::decode(value)
}

trait Field: Sized {
    fn encode(&self) -> Value;
    fn decode(value: &Value) -> Option<Self>;
}

impl Field for String {
    fn encode(&self) -> Value {
        self.as_str().into()
    }
    fn decode(v: &Value) -> Option<Self> {
        Some(v.text()?.into())
    }
}
impl Field for usize {
    fn encode(&self) -> Value {
        (*self).into()
    }
    fn decode(v: &Value) -> Option<Self> {
        v.offset()
    }
}
impl Field for u32 {
    fn encode(&self) -> Value {
        (*self as usize).into()
    }
    fn decode(v: &Value) -> Option<Self> {
        v.offset()?.try_into().ok()
    }
}
impl Field for [u32; 4] {
    fn encode(&self) -> Value {
        Value::Array(self.map(|n| n.encode()).into())
    }
    fn decode(v: &Value) -> Option<Self> {
        Vec::decode(v)?.try_into().ok()
    }
}
impl<T: Field> Field for Vec<T> {
    fn encode(&self) -> Value {
        Value::Array(self.iter().map(Field::encode).collect())
    }
    fn decode(v: &Value) -> Option<Self> {
        v.array()?.iter().map(T::decode).collect()
    }
}
impl<T: Field> Field for Option<T> {
    fn encode(&self) -> Value {
        self.as_ref().map_or(Value::Null, Field::encode)
    }
    fn decode(v: &Value) -> Option<Self> {
        match v {
            Value::Null => Some(None),
            _ => T::decode(v).map(Some),
        }
    }
}
impl<A: Field, B: Field> Field for (A, B) {
    fn encode(&self) -> Value {
        Value::Array(vec![self.0.encode(), self.1.encode()])
    }
    fn decode(v: &Value) -> Option<Self> {
        let [a, b] = v.array()? else { return None };
        Some((A::decode(a)?, B::decode(b)?))
    }
}

// One field list for both directions. An unknown field may be evidence, so never drop one.
macro_rules! fields {
    ($ty:ident { $($key:ident),+ }) => {
        impl Field for $ty {
            fn encode(&self) -> Value { object([$( (stringify!($key), self.$key.encode()) ),+]) }
            fn decode(v:&Value) -> Option<Self> {
                if v.object()?.len() != [$(stringify!($key)),+].len() { return None }
                Some(Self { $($key: Field::decode(v.get(stringify!($key))?)?),+ })
            }
        }
    };
}
fields!(Record {
    id,
    kind,
    edition,
    language,
    file,
    digest,
    places,
    dates,
    applies,
    mark,
    text,
    unread,
    links
});
fields!(Region { page, tenths });
fields!(Stated { value, at });
fields!(Text {
    inside,
    passages,
    paragraphs,
    commencement
});
fields!(Passage {
    labels,
    at,
    basis,
    extent,
    language,
    reasons
});
fields!(Unread { what, at });
fields!(Applies { from, condition });
fields!(Link {
    from,
    kind,
    to,
    resolved,
    made_by,
    maker,
    details,
    at
});

macro_rules! variants {
    ($ty:ident; $($unit:ident),*; $($single:ident),*; $($case:ident { $($field:ident),+ }),*) => {
        impl Field for $ty {
            fn encode(&self) -> Value {
                match self {
                    $(Self::$unit => stringify!($unit).into(),)*
                    $(Self::$single(x) => object([(stringify!($single), x.encode())]),)*
                    $(Self::$case { $($field),+ } => object([(stringify!($case),object([$( (stringify!($field),$field.encode()) ),+]))]),)*
                }
            }
            fn decode(v:&Value) -> Option<Self> {
                match v {
                    $(Value::String(s) if s == stringify!($unit) => Some(Self::$unit),)*
                    $(Value::Object(o) if o.len()==1 && o[0].0 == stringify!($single) => Some(Self::$single(Field::decode(&o[0].1)?)),)*
                    $(Value::Object(o) if o.len()==1 && o[0].0 == stringify!($case) => {
                        let inner = &o[0].1;
                        if inner.object()?.len() != [$(stringify!($field)),+].len() {return None}
                        Some(Self::$case { $($field: Field::decode(inner.get(stringify!($field))?)?),+ })
                    },)*
                    _ => None,
                }
            }
        }
    };
}
variants!(Place; ; ; Bytes {start,end}, Page {regions,words});
variants!(Basis; Marked,Order,Unclear; ; );
variants!(Mark; Withdrawn,Replaced; ; );
variants!(DateRole; IssuedOn,SignedOn,DecidedOn,ConcludedOn,HeldOn,SubmittedOn,PublishedOn,IdentifierCreatedOn,TextModifiedOn,RecordModifiedOn; ; );
variants!(Extent; Whole,HoldsOthers,OpeningOnly,EndNotCertain; ; Shortened {element,left_out});
variants!(MadeBy; Publisher,Machine,NotStated; Another; );
variants!(Resolved; ; ByNumber; ByFields {id,rest});
variants!(Detail; ToEdition,ToAsKnownOn,FromIssuedBy; FromDate; );

#[test]
fn program_preserves_page_coordinates_and_refuses_extra_claims() {
    let row = Record {
        id: Some(Stated::on_page(
            "Kite",
            vec![Region {
                page: 2,
                tenths: [5, 20, 72, 135],
            }],
        )),
        ..Record::default()
    };
    let line = records_json(std::slice::from_ref(&row));
    assert_eq!(
        records(&Value::parse(line.as_bytes()).unwrap()),
        Some(vec![row])
    );
    for bad in [
        r#"{"page":2,"tenths":[5,20,72,135],"extra":true}"#,
        r#"{"page":4294967296,"tenths":[5,20,72,135]}"#,
    ] {
        assert!(Region::decode(&Value::parse(bad.as_bytes()).unwrap()).is_none());
    }
}
