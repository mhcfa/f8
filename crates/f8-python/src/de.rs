//! Strict PyO3 Serde deserializer enforcing exact Python type fidelity.

use pyo3::prelude::*;
use pyo3::types::{
    PyBool, PyByteArray, PyBytes, PyDict, PyFloat, PyFrozenSet, PyInt, PyList, PyMapping,
    PySequence, PySet, PyString, PyTuple,
};
use pythonize::PythonizeError;
use serde::Deserialize;
use serde::de::{self, IntoDeserializer};

/// Deserializes a Python object into `T` without permissive truthy, bool-as-int,
/// duck-typed numeric, set-as-sequence, bare-string-as-sequence, or dict-wrapped unit-variant
/// coercions.
pub(crate) fn depythonize_strict<'a, 'py, T>(
    obj: &'a Bound<'py, PyAny>,
) -> Result<T, PythonizeError>
where
    T: Deserialize<'a>,
{
    T::deserialize(&mut StrictDepythonizer::from_object(obj))
}

struct StrictDepythonizer<'a, 'py> {
    input: &'a Bound<'py, PyAny>,
}

impl<'a, 'py> StrictDepythonizer<'a, 'py> {
    fn from_object(input: &'a Bound<'py, PyAny>) -> Self {
        Self { input }
    }

    fn unexpected_type_error(&self, expecting: &dyn de::Expected) -> PythonizeError {
        let type_name = self
            .input
            .get_type()
            .qualname()
            .map_or_else(|_| "unknown".to_string(), |name| name.to_string());
        de::Error::custom(format!("invalid type: '{type_name}', expected {expecting}"))
    }

    fn sequence_access(
        &self,
        expected_len: Option<usize>,
    ) -> Result<StrictSequenceAccess<'a, 'py>, PythonizeError> {
        if self.input.is_instance_of::<PyString>()
            || self.input.is_instance_of::<PyBytes>()
            || self.input.is_instance_of::<PyByteArray>()
            || self.input.is_instance_of::<PySet>()
            || self.input.is_instance_of::<PyFrozenSet>()
        {
            return Err(self.unexpected_type_error(&"a sequence"));
        }

        let seq = self.input.downcast::<PySequence>()?;
        let len = self.input.len()?;

        if let Some(expected) = expected_len
            && expected != len
        {
            let expected_desc = format!("sequence of length {expected}");
            return Err(de::Error::invalid_length(len, &expected_desc.as_str()));
        }

        Ok(StrictSequenceAccess::new(seq, len))
    }

    fn dict_access(&self) -> Result<StrictMapAccess<'py>, PythonizeError> {
        StrictMapAccess::new(self.input.downcast::<PyMapping>()?)
    }

    fn deserialize_any_int<'de, V>(
        &self,
        int: &Bound<'_, PyInt>,
        visitor: V,
    ) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        if let Ok(x) = int.extract::<u64>() {
            if let Ok(x) = u8::try_from(x) {
                visitor.visit_u8(x)
            } else if let Ok(x) = u16::try_from(x) {
                visitor.visit_u16(x)
            } else if let Ok(x) = u32::try_from(x) {
                visitor.visit_u32(x)
            } else {
                visitor.visit_u64(x)
            }
        } else if let Ok(x) = int.extract::<i64>() {
            if let Ok(x) = i8::try_from(x) {
                visitor.visit_i8(x)
            } else if let Ok(x) = i16::try_from(x) {
                visitor.visit_i16(x)
            } else if let Ok(x) = i32::try_from(x) {
                visitor.visit_i32(x)
            } else {
                visitor.visit_i64(x)
            }
        } else {
            let x: f64 = int.extract()?;
            if !x.is_finite() {
                return Err(de::Error::custom(
                    "integer value overflows finite f64 range",
                ));
            }
            visitor.visit_f64(x)
        }
    }
}

macro_rules! deserialize_strict_int {
    ($method:ident => $visit:ident, $ty:ty) => {
        fn $method<V>(self, visitor: V) -> Result<V::Value, PythonizeError>
        where
            V: de::Visitor<'de>,
        {
            if let Ok(b) = self.input.downcast::<PyBool>() {
                return Err(de::Error::invalid_type(
                    de::Unexpected::Bool(b.is_true()),
                    &visitor,
                ));
            }
            let int_obj = self.input.downcast::<PyInt>()?;
            let value: $ty = int_obj.extract()?;
            visitor.$visit(value)
        }
    };
}

impl<'de> de::Deserializer<'de> for &'_ mut StrictDepythonizer<'_, '_> {
    type Error = PythonizeError;

    fn deserialize_any<V>(self, visitor: V) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        let obj = self.input;

        if obj.is_none() {
            self.deserialize_unit(visitor)
        } else if obj.is_instance_of::<PyBool>() {
            self.deserialize_bool(visitor)
        } else if let Ok(x) = obj.downcast::<PyInt>() {
            self.deserialize_any_int(x, visitor)
        } else if obj.is_instance_of::<PyList>() || obj.is_instance_of::<PyTuple>() {
            self.deserialize_tuple(obj.len()?, visitor)
        } else if obj.is_instance_of::<PyDict>() {
            self.deserialize_map(visitor)
        } else if obj.is_instance_of::<PyString>() {
            self.deserialize_str(visitor)
        } else if obj.is_instance_of::<PyBytes>() || obj.is_instance_of::<PyByteArray>() {
            self.deserialize_bytes(visitor)
        } else if obj.is_instance_of::<PyFloat>() {
            self.deserialize_f64(visitor)
        } else if obj.downcast::<PySequence>().is_ok() {
            self.deserialize_tuple(obj.len()?, visitor)
        } else if obj.downcast::<PyMapping>().is_ok() {
            self.deserialize_map(visitor)
        } else {
            let type_name = obj
                .get_type()
                .qualname()
                .map_or_else(|_| "unknown".to_string(), |name| name.to_string());
            Err(de::Error::custom(format!("unsupported type {type_name}")))
        }
    }

    fn deserialize_bool<V>(self, visitor: V) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        let b = self.input.downcast::<PyBool>()?;
        visitor.visit_bool(b.is_true())
    }

    fn deserialize_char<V>(self, visitor: V) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        let s = self.input.downcast::<PyString>()?.to_cow()?;
        let mut chars = s.chars();
        match (chars.next(), chars.next()) {
            (Some(ch), None) => visitor.visit_char(ch),
            (None, _) | (Some(_), Some(_)) => Err(de::Error::invalid_length(
                s.chars().count(),
                &"a str of length 1",
            )),
        }
    }

    deserialize_strict_int!(deserialize_i8 => visit_i8, i8);
    deserialize_strict_int!(deserialize_i16 => visit_i16, i16);
    deserialize_strict_int!(deserialize_i32 => visit_i32, i32);
    deserialize_strict_int!(deserialize_i64 => visit_i64, i64);
    deserialize_strict_int!(deserialize_i128 => visit_i128, i128);
    deserialize_strict_int!(deserialize_u8 => visit_u8, u8);
    deserialize_strict_int!(deserialize_u16 => visit_u16, u16);
    deserialize_strict_int!(deserialize_u32 => visit_u32, u32);
    deserialize_strict_int!(deserialize_u64 => visit_u64, u64);
    deserialize_strict_int!(deserialize_u128 => visit_u128, u128);

    fn deserialize_f32<V>(self, visitor: V) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        if let Ok(b) = self.input.downcast::<PyBool>() {
            return Err(de::Error::invalid_type(
                de::Unexpected::Bool(b.is_true()),
                &visitor,
            ));
        }
        if let Ok(f) = self.input.downcast::<PyFloat>() {
            return visitor.visit_f32(f.value() as f32);
        }
        if let Ok(int_obj) = self.input.downcast::<PyInt>() {
            let value: f32 = int_obj.extract()?;
            if !value.is_finite() {
                return Err(de::Error::custom(
                    "integer value overflows finite f32 range",
                ));
            }
            return visitor.visit_f32(value);
        }
        Err(self.unexpected_type_error(&visitor))
    }

    fn deserialize_f64<V>(self, visitor: V) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        if let Ok(b) = self.input.downcast::<PyBool>() {
            return Err(de::Error::invalid_type(
                de::Unexpected::Bool(b.is_true()),
                &visitor,
            ));
        }
        if let Ok(f) = self.input.downcast::<PyFloat>() {
            return visitor.visit_f64(f.value());
        }
        if let Ok(int_obj) = self.input.downcast::<PyInt>() {
            let value: f64 = int_obj.extract()?;
            if !value.is_finite() {
                return Err(de::Error::custom(
                    "integer value overflows finite f64 range",
                ));
            }
            return visitor.visit_f64(value);
        }
        Err(self.unexpected_type_error(&visitor))
    }

    fn deserialize_str<V>(self, visitor: V) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        let s = self.input.downcast::<PyString>()?;
        visitor.visit_str(&s.to_cow()?)
    }

    fn deserialize_string<V>(self, visitor: V) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        self.deserialize_str(visitor)
    }

    fn deserialize_bytes<V>(self, visitor: V) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        if let Ok(b) = self.input.downcast::<PyBytes>() {
            visitor.visit_bytes(b.as_bytes())
        } else if let Ok(ba) = self.input.downcast::<PyByteArray>() {
            visitor.visit_byte_buf(ba.to_vec())
        } else {
            Err(self.unexpected_type_error(&visitor))
        }
    }

    fn deserialize_byte_buf<V>(self, visitor: V) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        self.deserialize_bytes(visitor)
    }

    fn deserialize_option<V>(self, visitor: V) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        if self.input.is_none() {
            visitor.visit_none()
        } else {
            visitor.visit_some(self)
        }
    }

    fn deserialize_unit<V>(self, visitor: V) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        if self.input.is_none() {
            visitor.visit_unit()
        } else {
            Err(de::Error::custom("expected None"))
        }
    }

    fn deserialize_unit_struct<V>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        self.deserialize_unit(visitor)
    }

    fn deserialize_newtype_struct<V>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V>(self, visitor: V) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        visitor.visit_seq(self.sequence_access(None)?)
    }

    fn deserialize_tuple<V>(self, len: usize, visitor: V) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        visitor.visit_seq(self.sequence_access(Some(len))?)
    }

    fn deserialize_tuple_struct<V>(
        self,
        _name: &'static str,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        visitor.visit_seq(self.sequence_access(Some(len))?)
    }

    fn deserialize_map<V>(self, visitor: V) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        visitor.visit_map(self.dict_access()?)
    }

    fn deserialize_struct<V>(
        self,
        _name: &'static str,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        self.deserialize_map(visitor)
    }

    fn deserialize_enum<V>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        let item = self.input;
        if let Ok(s) = item.downcast::<PyString>() {
            visitor.visit_enum(s.to_cow()?.into_deserializer())
        } else if let Ok(m) = item.downcast::<PyMapping>() {
            let len = m.len()?;
            if len != 1 {
                return Err(de::Error::invalid_length(
                    len,
                    &"tagged enum mapping with exactly 1 key",
                ));
            }
            let variant: Bound<'_, PyString> = m
                .keys()?
                .get_item(0)?
                .downcast_into::<PyString>()
                .map_err(|_| {
                <PythonizeError as de::Error>::custom("dict keys must have type str")
            })?;
            let value = m.get_item(&variant)?;
            visitor.visit_enum(StrictEnumAccess::new(&value, variant))
        } else {
            Err(de::Error::custom("expected either a str or dict for enum"))
        }
    }

    fn deserialize_identifier<V>(self, visitor: V) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        let s = self
            .input
            .downcast::<PyString>()
            .map_err(|_| <PythonizeError as de::Error>::custom("dict keys must have type str"))?;
        visitor.visit_str(&s.to_cow()?)
    }

    fn deserialize_ignored_any<V>(self, visitor: V) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        visitor.visit_unit()
    }
}

struct StrictSequenceAccess<'a, 'py> {
    seq: &'a Bound<'py, PySequence>,
    index: usize,
    len: usize,
}

impl<'a, 'py> StrictSequenceAccess<'a, 'py> {
    fn new(seq: &'a Bound<'py, PySequence>, len: usize) -> Self {
        Self { seq, index: 0, len }
    }
}

impl<'de> de::SeqAccess<'de> for StrictSequenceAccess<'_, '_> {
    type Error = PythonizeError;

    fn next_element_seed<T>(&mut self, seed: T) -> Result<Option<T::Value>, PythonizeError>
    where
        T: de::DeserializeSeed<'de>,
    {
        if self.index < self.len {
            let item = self.seq.get_item(self.index)?;
            self.index += 1;
            seed.deserialize(&mut StrictDepythonizer::from_object(&item))
                .map(Some)
        } else {
            Ok(None)
        }
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.len.saturating_sub(self.index))
    }
}

struct StrictMapAccess<'py> {
    keys: Bound<'py, PyList>,
    values: Bound<'py, PyList>,
    key_idx: usize,
    val_idx: usize,
    len: usize,
}

impl<'py> StrictMapAccess<'py> {
    fn new(map: &Bound<'py, PyMapping>) -> Result<Self, PythonizeError> {
        let keys = map.keys()?;
        let values = map.values()?;
        let len = map.len()?;
        Ok(Self {
            keys,
            values,
            key_idx: 0,
            val_idx: 0,
            len,
        })
    }
}

impl<'de> de::MapAccess<'de> for StrictMapAccess<'_> {
    type Error = PythonizeError;

    fn next_key_seed<K>(&mut self, seed: K) -> Result<Option<K::Value>, PythonizeError>
    where
        K: de::DeserializeSeed<'de>,
    {
        if self.key_idx < self.len {
            let item = self.keys.get_item(self.key_idx)?;
            self.key_idx += 1;
            seed.deserialize(&mut StrictDepythonizer::from_object(&item))
                .map(Some)
        } else {
            Ok(None)
        }
    }

    fn next_value_seed<V>(&mut self, seed: V) -> Result<V::Value, PythonizeError>
    where
        V: de::DeserializeSeed<'de>,
    {
        let item = self.values.get_item(self.val_idx)?;
        self.val_idx += 1;
        seed.deserialize(&mut StrictDepythonizer::from_object(&item))
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.len.saturating_sub(self.key_idx))
    }
}

struct StrictEnumAccess<'a, 'py> {
    de: StrictDepythonizer<'a, 'py>,
    variant: Bound<'py, PyString>,
}

impl<'a, 'py> StrictEnumAccess<'a, 'py> {
    fn new(obj: &'a Bound<'py, PyAny>, variant: Bound<'py, PyString>) -> Self {
        Self {
            de: StrictDepythonizer::from_object(obj),
            variant,
        }
    }
}

impl<'de> de::EnumAccess<'de> for StrictEnumAccess<'_, '_> {
    type Error = PythonizeError;
    type Variant = Self;

    fn variant_seed<V>(self, seed: V) -> Result<(V::Value, Self::Variant), PythonizeError>
    where
        V: de::DeserializeSeed<'de>,
    {
        let cow = self.variant.to_cow()?;
        let de: de::value::StrDeserializer<'_, PythonizeError> = cow.as_ref().into_deserializer();
        let val = seed.deserialize(de)?;
        Ok((val, self))
    }
}

impl<'de> de::VariantAccess<'de> for StrictEnumAccess<'_, '_> {
    type Error = PythonizeError;

    fn unit_variant(self) -> Result<(), PythonizeError> {
        Err(de::Error::invalid_type(
            de::Unexpected::Map,
            &"unit variant",
        ))
    }

    fn newtype_variant_seed<T>(mut self, seed: T) -> Result<T::Value, PythonizeError>
    where
        T: de::DeserializeSeed<'de>,
    {
        seed.deserialize(&mut self.de)
    }

    fn tuple_variant<V>(self, len: usize, visitor: V) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        visitor.visit_seq(self.de.sequence_access(Some(len))?)
    }

    fn struct_variant<V>(
        self,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, PythonizeError>
    where
        V: de::Visitor<'de>,
    {
        visitor.visit_map(self.de.dict_access()?)
    }
}
