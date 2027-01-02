// Items and members, and how the parser goes on after an error in one.

use base.names
use parse.lexer.TokenKind
use parse.parser.Parser
use parse.syntax_errors.ErrorKind
use parse.syntax_errors.ParseError
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

// Where a function is.
@derive(Copy, Eq)
enum Place { File, Impl, Trait }

fn is_item_attribute(name: u32) -> bool {
    name == names.FAST_MATH || name == names.UNION || name == names.NAME || (name >= names.ALIGN && name <= names.NOINLINE)
}

fn is_repeatable(name: u32) -> bool {
    name == names.DERIVE || name == names.LINK || name == names.REFERENCE_CASE
}

impl Parser {
    // All items up to the end of the file.
    pub fn parse_items(inout self) {
        self.skip_newlines()
        while !self.at(TokenKind.Eof) {
            let at = self.pos
            let (nodes, extra, parts) = (self.tree.nodes.len(), self.tree.extra.len(), self.tree.parts.len())
            self.item_errors = self.errors.len()
            match self.parse_item() {
                Ok(_) => {
                    if self.errors.len() == self.item_errors {
                        match self.expect_line_end(ErrorKind.LineEndOfItem) {
                            Ok(_) => {}
                            Err(e) => self.record(e)
                        }
                    }
                    self.skip_newlines()
                    if self.errors.len() == self.item_errors { continue }
                    // Its last `}` may be the wrong one.
                }
                Err(e) => {
                    self.record(e)
                    self.waiting.clear()
                    self.tree.nodes.truncate(nodes)
                    self.tree.extra.truncate(extra)
                    self.tree.parts.truncate(parts)
                    if self.pos == at { self.pos += 1 }
                }
            }
            while !self.at(TokenKind.Eof) && !self.is_item(self.pos) { self.pos += 1 }
        }
    }

    // An item with its members.
    fn parse_item(inout self) -> Result[(), ParseError] {
        if self.parse_item_alone()? { self.parse_members()? }
        Ok(())
    }

    // An item without its members, up to the next token that is not its own. Gives false after an error.
    pub fn parse_item_again(inout self) -> bool {
        let is_right = match self.parse_item_alone() {
            Ok(has_members) => if has_members { self.open_brace().is_ok() } else { self.expect_line_end(ErrorKind.LineEndOfItem).is_ok() }
            Err(_) => false,
        }
        self.skip_newlines()
        is_right
    }

    // The part of an item, and whether it has members, in front of whose `{` it ends.
    fn parse_item_alone(inout self) -> Result[bool, ParseError] {
        self.start_part()
        let start = self.pos
        let from = self.waiting.len()
        while self.at(TokenKind.At) {
            let attr = self.parse_attribute(from)?
            self.waiting.push(attr)
            self.skip_newlines()
        }
        // What calls a function from outside of the program, which knows no `requires`.
        var (flags, caller, is_relaxed) = (0u32, 0u32, NONE)
        for i in from..self.waiting.len() {
            let name = self.tree.nodes[checked (self.part.nodes + self.waiting[i]).to_usize()].a
            if name == names.FAST_MATH { flags = flags | tree.FAST_MATH }
            if name == names.COLD { flags = flags | tree.COLD }
            if name == names.RELAXED && is_relaxed == NONE { is_relaxed = self.waiting[i] }
            // The first of `export`, `test` and `reference` counts.
            let is_first = name == names.EXPORT || (name == names.TEST && caller != names.EXPORT) || (name == names.REFERENCE && caller == 0)
            if is_first { caller = name }
        }
        if is_relaxed != NONE {
            return Err(self.error(ErrorKind.RelaxedAttribute, self.first_of(is_relaxed), self.last_of(is_relaxed)))
        }
        let is_pub = self.eat(TokenKind.Pub)
        let first = self.pos
        var has_members = false
        let decl = match self.kind() {
            TokenKind.Fn => self.parse_fn(first, flags, Place.File, caller)?,
            TokenKind.Unsafe => {
                self.bump()
                if self.at(TokenKind.Impl) {
                    has_members = true
                    self.parse_impl_head(first)?
                } else {
                    self.parse_fn(first, flags | tree.UNSAFE, Place.File, caller)?
                }
            }
            TokenKind.Extern => self.parse_extern_fn()?,
            TokenKind.Type => self.parse_type_def()?,
            TokenKind.Enum => self.parse_enum()?,
            TokenKind.Trait => {
                has_members = true
                self.parse_trait_head()?
            }
            TokenKind.Impl => {
                has_members = true
                self.parse_impl_head(first)?
            }
            TokenKind.Use => self.parse_use()?,
            TokenKind.Comptime => self.parse_comptime()?,
            _ => return Err(self.no_item())
        }
        let (at, count) = (self.extra_place(), self.count_from(from))
        self.tree.extra.push(if is_pub { 1 } else { 0 })
        self.tree.extra.push(count)
        self.take_list(from)
        let _ = self.add(NodeKind.Item, start, self.last_of(decl), decl, at)
        self.end_part()
        Ok(has_members)
    }

    @cold
    fn no_item(self) -> ParseError {
        if !self.at(TokenKind.Ident) { return self.error_here(ErrorKind.Item) }
        let name = self.value()
        self.error_here(if name == names.STRUCT {
            ErrorKind.StructItem
        } else if name != names.CONST {
            ErrorKind.Item
        } else if self.kind_at(self.pos + 1) == TokenKind.Fn {
            ErrorKind.ConstFn
        } else {
            ErrorKind.ConstItem
        })
    }

    // `@name` or `@name(..)`. The attributes before it are from `from` on in `waiting`.
    fn parse_attribute(inout self, from: usize) -> Result[u32, ParseError] {
        let start = self.pos
        self.bump()
        let name = self.expect_ident()?
        if !is_item_attribute(name) && name != names.RELAXED {
            return Err(self.error(ErrorKind.UnknownAttribute, start, start + 1))
        }
        for i in from..self.waiting.len() {
            let other = self.tree.nodes[checked (self.part.nodes + self.waiting[i]).to_usize()].a
            if other == name && !is_repeatable(name) {
                return Err(self.error(ErrorKind.RepeatedAttribute, start, start + 1))
            }
        }
        let args = self.waiting.len()
        if self.eat(TokenKind.LParen) {
            while !self.at_end(TokenKind.RParen) {
                let arg = if name == names.REFERENCE_CASE { self.parse_expr()? } else { self.parse_attribute_arg()? }
                self.waiting.push(arg)
                if !self.eat(TokenKind.Comma) { break }
            }
            let _ = self.expect(TokenKind.RParen)?
        }
        let (at, count) = (self.extra_place(), self.count_from(args))
        let has_exprs = name == names.REFERENCE_CASE
        self.tree.extra.push(if has_exprs { 0 } else { count })
        self.tree.extra.push(if has_exprs { count } else { 0 })
        self.take_list(args)
        Ok(self.finish(NodeKind.Attr, start, name, at))
    }

    // `"text"`, `1`, `name`, `name = value` or `name: value`. Gives its first token.
    fn parse_attribute_arg(inout self) -> Result[u32, ParseError] {
        let place = self.token_place(self.pos)
        if self.at_number() || self.at(TokenKind.StrLit) {
            self.bump()
            return Ok(place)
        }
        let _ = self.expect_ident()?
        if self.eat(TokenKind.Eq) || self.eat(TokenKind.Colon) {
            let is_negative = self.eat(TokenKind.Minus)
            if self.at_number() || (self.at(TokenKind.StrLit) && !is_negative) {
                self.bump()
            } else {
                let _ = self.expect_ident()?
            }
        }
        Ok(place)
    }

    fn at_number(self) -> bool { self.at(TokenKind.IntLit) || self.at(TokenKind.FloatLit) }

    // `[T: A + B, comptime N: usize, T.Item = i64]` or nothing, to `waiting`.
    fn parse_generics(inout self) -> Result[(), ParseError] {
        if !self.eat(TokenKind.LBracket) { return Ok(()) }
        let from = self.waiting.len()
        while !self.at_end(TokenKind.RBracket) {
            let start = self.pos
            let generic = if self.eat(TokenKind.Comptime) {
                let name = self.expect_ident()?
                let ty = if self.eat(TokenKind.Colon) { self.parse_type()? } else { NONE }
                self.add(NodeKind.ComptimeGeneric, start, if ty == NONE { start + 1 } else { self.last_of(ty) }, name, ty)
            } else {
                let name = self.expect_ident()?
                if self.eat(TokenKind.Dot) {
                    self.parse_assoc_bound(start, name, from)?
                } else {
                    let bounds = self.waiting.len()
                    if self.eat(TokenKind.Colon) { self.parse_bounds()? }
                    let (at, count) = (self.extra_place(), self.count_from(bounds))
                    self.tree.extra.push(count)
                    self.take_list(bounds)
                    self.finish(NodeKind.Generic, start, name, at)
                }
            }
            self.waiting.push(generic)
            if !self.eat(TokenKind.Comma) { break }
        }
        let _ = self.expect(TokenKind.RBracket)?
        Ok(())
    }

    // `A + B` after the `:` of a type parameter, to `waiting`.
    fn parse_bounds(inout self) -> Result[(), ParseError] {
        loop {
            let name = self.expect_ident()?
            self.waiting.push(name)
            if !self.eat(TokenKind.Plus) { return Ok(()) }
        }
    }

    // The rest of `I.Item: A + B` or `I.Item = T`, behind the dot. The generics before it are from `generics` on in
    // `waiting`.
    fn parse_assoc_bound(inout self, start: usize, owner: u32, generics: usize) -> Result[u32, ParseError] {
        let name = self.expect_ident()?
        let from = self.waiting.len()
        var (ty, last) = (NONE, start)
        if self.eat(TokenKind.Eq) {
            ty = self.parse_type()?
            last = self.last_of(ty)
        } else {
            if !self.eat(TokenKind.Colon) { return Err(self.error(ErrorKind.AssocColon, start, self.pos)) }
            self.parse_bounds()?
            last = self.pos - 1
        }
        var has_owner = false
        for i in generics..from {
            let other = self.tree.nodes[checked (self.part.nodes + self.waiting[checked i]).to_usize()]
            has_owner = has_owner || (other.kind == NodeKind.Generic && other.a == owner)
        }
        if !has_owner { return Err(self.error(ErrorKind.AssocOwner, start, last)) }
        let (at, count) = (self.extra_place(), self.count_from(from))
        self.tree.extra.push(owner)
        self.tree.extra.push(ty)
        self.tree.extra.push(count)
        self.take_list(from)
        Ok(self.add(NodeKind.AssocBound, start, last, name, at))
    }

    // A function whose next token is `fn`, with its place from token `first` on. `caller` is the attribute that says who
    // calls it, or 0.
    fn parse_fn(inout self, first: usize, given: u32, place: Place, caller: u32) -> Result[u32, ParseError] {
        var flags = given
        let _ = self.expect(TokenKind.Fn)?
        let name = self.expect_ident()?
        let from = self.waiting.len()
        self.parse_generics()?
        let generics = self.count_from(from)
        let _ = self.expect(TokenKind.LParen)?
        while !self.at_end(TokenKind.RParen) {
            let param = self.parse_param(place)?
            self.waiting.push(param)
            if !self.eat(TokenKind.Comma) { break }
        }
        var last = self.expect(TokenKind.RParen)?
        let params = self.count_from(from) - generics
        var result = NONE
        if self.eat(TokenKind.Arrow) {
            if place != Place.Trait {
                if self.eat(TokenKind.Let) {
                    flags = flags | tree.LET_PLACE
                } else if self.eat(TokenKind.Inout) {
                    flags = flags | tree.INOUT_PLACE
                }
            }
            result = self.parse_type()?
            last = self.last_of(result)
        }
        let requires = self.parse_requires()?
        if requires != NONE && place == Place.Trait {
            return Err(self.error(ErrorKind.TraitRequires, self.first_of(requires), self.last_of(requires)))
        }
        var body = NONE
        if place != Place.Trait || self.at_brace() {
            body = self.parse_block()?
            last = self.pos - 1
        }
        if requires != NONE && place == Place.File && (caller != 0 || name == names.MAIN) {
            let kind = if caller == names.EXPORT {
                ErrorKind.ExportRequires
            } else if caller == names.TEST {
                ErrorKind.TestRequires
            } else if caller == names.REFERENCE {
                ErrorKind.ReferenceRequires
            } else {
                ErrorKind.MainRequires
            }
            return Err(self.error(kind, self.first_of(requires), self.last_of(requires)))
        }
        let at = self.extra_place()
        self.tree.extra.push(flags)
        self.tree.extra.push(result)
        self.tree.extra.push(requires)
        self.tree.extra.push(body)
        self.tree.extra.push(generics)
        self.tree.extra.push(params)
        self.take_list(from)
        Ok(self.add(NodeKind.Fn, first, last, name, at))
    }

    fn parse_param(inout self, place: Place) -> Result[u32, ParseError] {
        let start = self.pos
        var (kind, self_kind) = (NodeKind.Param, NodeKind.SelfParam)
        if self.eat(TokenKind.Inout) {
            kind = NodeKind.InoutParam
            self_kind = NodeKind.InoutSelfParam
        } else if self.eat(TokenKind.Move) {
            kind = NodeKind.MoveParam
            self_kind = NodeKind.MoveSelfParam
        } else if place != Place.Trait && self.eat(TokenKind.Comptime) {
            kind = NodeKind.ComptimeParam
            self_kind = NodeKind.ComptimeSelfParam
        }
        let name = self.expect_ident_or_self()?
        if name == names.SELF {
            if place == Place.File { return Err(self.error(ErrorKind.SelfOutside, self.pos - 1, self.pos - 1)) }
            return Ok(self.finish(self_kind, start, 0, 0))
        }
        let _ = self.expect(TokenKind.Colon)?
        let ty = self.parse_type()?
        Ok(self.add(kind, start, self.last_of(ty), name, ty))
    }

    // `extern "C" fn name(a: A, ...) -> R` or `extern "C" let name: T`
    fn parse_extern_fn(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        self.bump()
        if !self.at(TokenKind.StrLit) { return Err(self.error_here(ErrorKind.Abi)) }
        self.bump()
        if self.eat(TokenKind.Let) {
            let name = self.expect_ident()?
            let _ = self.expect(TokenKind.Colon)?
            let ty = self.parse_type()?
            let at = self.extra_place()
            self.tree.extra.push(self.token_place(start + 1))
            self.tree.extra.push(ty)
            return Ok(self.add(NodeKind.ExternLet, start, self.last_of(ty), name, at))
        }
        let _ = self.expect(TokenKind.Fn)?
        let name = self.expect_ident()?
        let _ = self.expect(TokenKind.LParen)?
        let from = self.waiting.len()
        var is_variadic = false
        while !self.at_end(TokenKind.RParen) {
            if self.at(TokenKind.DotDot) && self.kind_at(self.pos + 1) == TokenKind.Dot {
                self.bump()
                self.bump()
                is_variadic = true
                let _ = self.eat(TokenKind.Comma)
                break
            }
            let first = self.pos
            let param = self.expect_ident()?
            let _ = self.expect(TokenKind.Colon)?
            let ty = self.parse_type()?
            let id = self.add(NodeKind.Param, first, self.last_of(ty), param, ty)
            self.waiting.push(id)
            if !self.eat(TokenKind.Comma) { break }
        }
        var last = self.expect(TokenKind.RParen)?
        var result = NONE
        if self.eat(TokenKind.Arrow) {
            result = self.parse_type()?
            last = self.last_of(result)
        }
        let (at, count) = (self.extra_place(), self.count_from(from))
        self.tree.extra.push(self.token_place(start + 1) | (if is_variadic { tree.VARIADIC } else { 0 }))
        self.tree.extra.push(result)
        self.tree.extra.push(count)
        self.take_list(from)
        Ok(self.add(NodeKind.ExternFn, start, last, name, at))
    }

    fn parse_type_def(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        self.bump()
        let name = self.expect_ident()?
        let from = self.waiting.len()
        self.parse_generics()?
        let generics = self.count_from(from)
        self.open_brace()?
        self.skip_newlines()
        while !self.at_end(TokenKind.RBrace) {
            let first = self.pos
            if self.at(TokenKind.At) { self.parse_field_name()? }
            let kind = if self.eat(TokenKind.Pub) { NodeKind.PubFieldDef } else { NodeKind.FieldDef }
            let field = self.expect_ident()?
            let _ = self.expect(TokenKind.Colon)?
            let ty = self.parse_type()?
            let id = self.add(kind, first, self.last_of(ty), field, ty)
            self.waiting.push(id)
            if !self.eat(TokenKind.Comma) { self.expect_line_end(ErrorKind.LineEndOfField)? }
            self.skip_newlines()
        }
        let _ = self.expect(TokenKind.RBrace)?
        Ok(self.finish_def(NodeKind.Type, start, name, generics, from))
    }

    // `@name("text")` in front of a field, whose node begins with it: see `attributes.outside_name`.
    fn parse_field_name(inout self) -> Result[(), ParseError] {
        let start = self.pos
        self.bump()
        if self.expect_ident()? != names.NAME { return Err(self.error(ErrorKind.UnknownFieldAttribute, start, start + 1)) }
        let has_text = self.eat(TokenKind.LParen) && self.eat(TokenKind.StrLit) && self.eat(TokenKind.RParen)
        if !has_text { return Err(self.error(ErrorKind.FieldName, start, start + 1)) }
        self.skip_newlines()
        if self.at(TokenKind.At) && self.kind_at(self.pos + 1) == TokenKind.Ident {
            let again = self.pos
            self.bump()
            let kind = if self.value() == names.NAME { ErrorKind.RepeatedAttribute } else { ErrorKind.UnknownFieldAttribute }
            return Err(self.error(kind, again, again + 1))
        }
        Ok(())
    }

    // The node of a type or enum whose generics and members are from `from` on in `waiting`.
    fn finish_def(inout self, kind: NodeKind, start: usize, name: u32, generics: u32, from: usize) -> u32 {
        let (at, count) = (self.extra_place(), self.count_from(from) - generics)
        self.tree.extra.push(generics)
        self.tree.extra.push(count)
        self.take_list(from)
        self.finish(kind, start, name, at)
    }

    fn parse_enum(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        self.bump()
        let name = self.expect_ident()?
        let from = self.waiting.len()
        self.parse_generics()?
        let generics = self.count_from(from)
        self.open_brace()?
        self.skip_newlines()
        while !self.at_end(TokenKind.RBrace) {
            let first = self.pos
            if self.at(TokenKind.At) { self.parse_field_name()? }
            let variant = self.expect_ident()?
            let fields = self.waiting.len()
            if self.eat(TokenKind.LParen) {
                while !self.at_end(TokenKind.RParen) {
                    let field = self.parse_variant_field()?
                    self.waiting.push(field)
                    if !self.eat(TokenKind.Comma) { break }
                }
                let _ = self.expect(TokenKind.RParen)?
            }
            let (at, count) = (self.extra_place(), self.count_from(fields))
            self.tree.extra.push(count)
            self.take_list(fields)
            let id = self.finish(NodeKind.Variant, first, variant, at)
            self.waiting.push(id)
            if !self.eat(TokenKind.Comma) { self.expect_line_end(ErrorKind.LineEndOfVariant)? }
            self.skip_newlines()
        }
        let _ = self.expect(TokenKind.RBrace)?
        Ok(self.finish_def(NodeKind.Enum, start, name, generics, from))
    }

    // `r: f64` or `f64`
    fn parse_variant_field(inout self) -> Result[u32, ParseError] {
        let first = self.pos
        var name = names.NO_NAME
        if self.at(TokenKind.Ident) && self.kind_at(first + 1) == TokenKind.Colon {
            name = self.expect_ident()?
            self.bump()
        }
        let ty = self.parse_type()?
        Ok(self.add(NodeKind.FieldDef, first, self.last_of(ty), name, ty))
    }

    fn parse_trait_head(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        self.bump()
        let name = self.expect_ident()?
        let from = self.waiting.len()
        self.parse_generics()?
        let (at, count) = (self.extra_place(), self.count_from(from))
        self.tree.extra.push(count)
        self.take_list(from)
        Ok(self.finish(NodeKind.Trait, start, name, at))
    }

    // `name` or `module.name`: the module or NO_NAME, and the name.
    fn parse_qualified(inout self) -> Result[(u32, u32), ParseError] {
        let name = self.expect_ident()?
        if !self.eat(TokenKind.Dot) { return Ok((names.NO_NAME, name)) }
        Ok((name, self.expect_ident()?))
    }

    // `impl[T] Type[T]` or `impl Trait for Type`, with its place from token `first` on.
    fn parse_impl_head(inout self, first: usize) -> Result[u32, ParseError] {
        let is_unsafe = self.pos > first
        self.bump()
        let from = self.waiting.len()
        self.parse_generics()?
        let generics = self.count_from(from)
        var (module, name) = self.parse_qualified()?
        var (trait_module, trait_name) = (names.NO_NAME, names.NO_NAME)
        let args = self.pos
        let has_args = self.eat(TokenKind.LBracket)
        if has_args { self.parse_type_args()? }
        if self.at(TokenKind.For) {
            if has_args { return Err(self.error(ErrorKind.TraitArgs, args, self.pos - 1)) }
            self.bump()
            trait_module = module
            trait_name = name
            let target = self.parse_qualified()?
            module = target.0
            name = target.1
            if self.eat(TokenKind.LBracket) { self.parse_type_args()? }
        }
        let (at, count) = (self.extra_place(), self.count_from(from) - generics)
        self.tree.extra.push(trait_module)
        self.tree.extra.push(trait_name)
        self.tree.extra.push(module)
        self.tree.extra.push(if is_unsafe { 1 } else { 0 })
        self.tree.extra.push(generics)
        self.tree.extra.push(count)
        self.take_list(from)
        Ok(self.finish(NodeKind.Impl, first, name, at))
    }

    fn parse_use(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        self.bump()
        let from = self.waiting.len()
        loop {
            let name = self.expect_ident()?
            self.waiting.push(name)
            self.check_double_colon()?
            if !self.eat(TokenKind.Dot) { break }
        }
        let (at, count) = (self.extra_place(), self.count_from(from))
        self.take_list(from)
        Ok(self.finish(NodeKind.Use, start, at, count))
    }

    // `comptime let NAME: T = value` or `comptime { .. }`
    fn parse_comptime(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        self.bump()
        if !self.eat(TokenKind.Let) {
            let block = self.parse_block()?
            return Ok(self.finish(NodeKind.ComptimeBlock, start, block, 0))
        }
        let name = self.expect_ident()?
        let ty = if self.eat(TokenKind.Colon) { self.parse_type()? } else { NONE }
        let _ = self.expect(TokenKind.Eq)?
        let value = self.parse_expr()?
        let at = self.extra_place()
        self.tree.extra.push(ty)
        self.tree.extra.push(value)
        Ok(self.add(NodeKind.ComptimeLet, start, self.last_of(value), name, at))
    }

    // The members of the impl or trait that is the last part, with the `{` and `}`.
    fn parse_members(inout self) -> Result[(), ParseError] {
        let head = self.tree.parts.len() - 1
        let is_trait = self.is_trait(head)
        self.open_brace()?
        self.skip_newlines()
        while !self.at_end(TokenKind.RBrace) {
            // An item that no member can be.
            let kind = self.kind()
            if kind == TokenKind.Impl || kind == TokenKind.Trait || kind == TokenKind.Enum || kind == TokenKind.Use {
                self.unwinding = true
                return Err(self.error_here(ErrorKind.BlockEnd))
            }
            let at = self.pos
            let (nodes, extra, parts) = (self.tree.nodes.len(), self.tree.extra.len(), self.tree.parts.len())
            match self.parse_member(is_trait) {
                Ok(_) => {}
                Err(e) => {
                    self.waiting.clear()
                    // After a member that is whole, only its line can be wrong.
                    if self.tree.parts.len() == parts {
                        self.tree.nodes.truncate(nodes)
                        self.tree.extra.truncate(extra)
                    }
                    self.recover_member(at, e)?
                }
            }
        }
        let close = self.expect(TokenKind.RBrace)?
        let members = self.tree.parts.len() - 1 - head
        self.tree.parts[checked head].members = members.wrapping_to_u32()
        self.tree.parts[checked head].close = close.wrapping_to_u32() - self.tree.parts[checked head].token
        Ok(())
    }

    // Whether part `head`, which has members, is a trait.
    pub fn is_trait(self, head: usize) -> bool {
        self.tree.root_kind(self.tree.parts[checked head]) == NodeKind.Trait
    }

    // A method or associated type, and the new lines behind it.
    pub fn parse_member(inout self, is_trait: bool) -> Result[(), ParseError] {
        self.start_part()
        let start = self.pos
        if self.eat(TokenKind.Type) {
            let name = self.expect_ident()?
            var ty = NONE
            if !is_trait {
                let _ = self.expect(TokenKind.Eq)?
                ty = self.parse_type()?
            }
            let _ = self.add(NodeKind.AssocType, start, if is_trait { start + 1 } else { self.last_of(ty) }, name, ty)
            self.end_part()
            self.expect_line_end(ErrorKind.LineEndOfAssocType)?
            self.skip_newlines()
            return Ok(())
        }
        var flags = 0u32
        if !is_trait {
            while self.at(TokenKind.At) { flags = self.parse_method_attribute(flags)? }
            if self.eat(TokenKind.Pub) { flags = flags | tree.PUB }
            if self.eat(TokenKind.Unsafe) { flags = flags | tree.UNSAFE }
        }
        let _ = self.parse_fn(self.pos, flags, if is_trait { Place.Trait } else { Place.Impl }, 0)?
        self.end_part()
        self.expect_line_end(ErrorKind.LineEndOfMethod)?
        self.skip_newlines()
        Ok(())
    }

    // `flags` with that of the attribute that comes next.
    fn parse_method_attribute(inout self, flags: u32) -> Result[u32, ParseError] {
        let start = self.pos
        self.bump()
        let name = self.expect_ident()?
        let flag = if name == names.COLD {
            tree.COLD
        } else if name == names.FAST_MATH {
            tree.FAST_MATH
        } else {
            let kind = if name == names.RELAXED { ErrorKind.RelaxedAttribute } else { ErrorKind.UnknownMethodAttribute }
            return Err(self.error(kind, start, start + 1))
        }
        if flags & flag != 0 { return Err(self.error(ErrorKind.RepeatedAttribute, start, start + 1)) }
        if name == names.COLD && self.eat(TokenKind.LParen) { return Err(self.error(ErrorKind.ColdArgs, start, start + 1)) }
        self.skip_newlines()
        Ok(flags | flag)
    }

    // After the error `e` in the member at token `at`, goes to the next one, or to the end of the impl.
    @cold
    fn recover_member(inout self, at: usize, e: ParseError) -> Result[(), ParseError] {
        if self.unwinding {
            if self.is_item(self.pos) { return Err(e) }
            self.record(e)
            return Ok(())
        }
        if self.declares(at) || self.errors.len() == self.item_errors { self.record(e) }
        self.pos = at
        var depth = 0usize
        loop {
            match self.kind() {
                TokenKind.Eof => return Ok(())
                TokenKind.LBrace => { depth += 1 }
                TokenKind.RBrace => {
                    if depth == 0 { return Ok(()) }
                    depth -= 1
                }
                _ => {
                    if self.pos > at && self.declares(self.pos) &&
                        ((depth == 0 && self.has_line_between(self.pos - 1, self.pos)) || self.is_item(self.pos)) { return Ok(()) }
                }
            }
            self.pos += 1
        }
    }
}
