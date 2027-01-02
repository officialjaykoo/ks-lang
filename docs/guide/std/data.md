# Formats

The traits of `std.data`, for packages that read and write a format. See [data](../data.md).

```text
trait Sink  // a format that is written: `value.encode(&sink)`
    put_bool(inout self, value: bool)  // a `bool`
    put_i64(inout self, value: i64)  // a number, also one of the smaller types
    put_u64(inout self, value: u64)  // the same without a sign
    put_i128(inout self, value: i128)  // a large number
    put_u128(inout self, value: u128)  // a large number without a sign
    put_f32(inout self, value: f32)  // an `f32`
    put_f64(inout self, value: f64)  // an `f64`
    put_str(inout self, value: Str)  // a text
    put_bytes(inout self, value: Slice[u8])  // raw bytes; writes a list of `u8` if the format does not say otherwise
    put_none(inout self)  // the `None` of an `Option`
    put_some(inout self)  // comes in front of the value of a `Some`; does nothing if the format does not say otherwise
    begin_list(inout self, count: usize)  // a `List`, an array or a tuple
    begin_item(inout self, i: usize)  // in front of each value of a list, and of a variant with several
    end_list(inout self, count: usize)  // the end of it
    begin_map(inout self, count: usize)  // a `Map`
    put_key[K: Encode](inout self, i: usize, key: K)  // in front of each value of a map
    end_map(inout self, count: usize)  // the end of it
    begin_fields(inout self, count: usize)  // a `type`, or the values of a variant that have names
    begin_field(inout self, i: usize, name: Str)  // in front of the value of each field; the name can stand in quotes as it is
    end_fields(inout self, count: usize)  // the end of it
    begin_variant(inout self, i: usize, name: Str, count: usize)  // variant `i` of an `enum`, with `count` values
    end_variant(inout self, count: usize)  // the end of it
trait Source  // a format that is read: `decode[T, S](&source)`
    type Error  // what the format gives when something is wrong
    fail(inout self, why: Fault) -> Self.Error  // the error at the place where the format is
    take_bool(inout self) -> Result[bool, Self.Error]  // a `bool`
    take_i64(inout self) -> Result[i64, Self.Error]  // a number; std looks whether it fits a smaller type
    take_u64(inout self) -> Result[u64, Self.Error]  // the same without a sign
    take_i128(inout self) -> Result[i128, Self.Error]  // a large number
    take_u128(inout self) -> Result[u128, Self.Error]  // a large number without a sign
    take_f32(inout self) -> Result[f32, Self.Error]  // an `f32`
    take_f64(inout self) -> Result[f64, Self.Error]  // an `f64`
    take_string(inout self) -> Result[String, Self.Error]  // a text
    take_bytes(inout self) -> Result[Bytes, Self.Error]  // raw bytes; reads a list of `u8` if the format does not say otherwise
    take_none(inout self) -> Result[bool, Self.Error]  // takes a `None` if there is one, or else the value of the `Some` comes next
    begin_list(inout self) -> Result[usize, Self.Error]  // a list; how many values it has, or 0 if the format does not say it in front of them
    next_item(inout self, i: usize, count: usize) -> Result[bool, Self.Error]  // whether value `i` comes, or else the end, which it takes
    begin_map(inout self) -> Result[usize, Self.Error]  // the same for a map
    take_key[K: Decode](inout self, i: usize, count: usize) -> Result[Option[K], Self.Error]  // key `i`, behind which its value comes, or `None` at the end
    begin_fields(inout self) -> Result[(), Self.Error]  // the fields of a `type`
    next_is(inout self, i: usize, name: Str) -> Result[bool, Self.Error]  // whether field `i` has this name, for fields in the order of the type; `Ok(false)` is always right, and slower
    next_field(inout self, i: usize, names: Slice[Str], at: usize) -> Result[usize, Self.Error]  // the number in `names` of the next field, or `names.len()` at the end; passes over others. `at` is the likely one
    begin_variant(inout self, names: Slice[Str]) -> Result[usize, Self.Error]  // the number in `names` of the variant; another name is an error
    begin_values(inout self, count: usize) -> Result[(), Self.Error]  // in front of its values; for more than one, `next_item` comes in front of each and at the end
    end_values(inout self, count: usize) -> Result[(), Self.Error]  // behind them
enum Fault  // what is wrong with a value, for `Source.fail`
    Missing(Str)  // a field that is no `Option` is not there
    Twice(Str)  // a field or key is there twice
    Range  // a number does not fit into its type
    Count(usize)  // an array, a tuple or a variant has another number of values than this
    Other(Str)  // what else a `decode` finds: a text that says what is wanted
functions
    decode[T: Decode, S: Source](inout from: S) -> Result[T, S.Error]  // a value of any type, as in `decode[User, Reader](&from)`
```
