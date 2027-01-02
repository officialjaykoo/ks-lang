"""Large programs in Pado and Rust that do the same, to measure how long builds take.

    python scripts/big_programs.py gen DIR LINES..     DIR/LINES/pado/*.pa and DIR/LINES/rust/src/*.rs, with about LINES lines each
    python scripts/big_programs.py time DIR ROUNDS PADO[=LABEL].. -- LINES..
        builds each of them with each compiler and with `cargo build --release`, in turns, and checks that all print the same
    python scripts/big_programs.py edit DIR ROUNDS PADO[=LABEL].. -- LINES..
        changes one function in both languages, then builds and checks (`pado check`, `cargo check`) with what the
        builds before left, again in turns

The same arguments always give the same programs. A file has about 500 lines, in Rust a module, as
rustc splits a crate by modules. `time` prints the shortest and the middle time, and the peak memory
of the largest process.
"""
import ctypes
import os
import random
import re
import shutil
import subprocess
import sys
import time
from ctypes import wintypes

FILE_LINES = 500


def arith(r, x, wrap):
    """A few steps of integer arithmetic on the `u64` variable `x`: a pair of Pado and Rust lines."""
    out = []
    for _ in range(wrap):
        a, b = r.randrange(3, 1 << 31) | 1, r.randrange(1, 31)
        out.append(r.choice([
            f'{x} = {x}.wrapping_mul({a}u64) ^ ({x} >> {b}u64)',
            f'{x} = {x}.wrapping_add({a}u64) ^ ({x} << {b}u64)',
            f'if {x} & {1 << (b % 7)}u64 == 0u64 {{ {x} = {x}.wrapping_add({a}u64) }}',
        ]))
    return out


def join(lines, indent):
    return '\n'.join(' ' * indent + s for s in lines)


def rust_lines(lines, indent):
    """Statements that are the same in both languages, but for the `;`."""
    return '\n'.join(' ' * indent + s + ('' if s.endswith('}') else ';') for s in lines)


def records(r, n):
    fields = [f'{w}{i}' for i, w in enumerate(r.sample(['price', 'stock', 'weight', 'sold', 'rank', 'level', 'owner', 'zone'], r.randrange(3, 7)))]
    init_pado = ', '.join(f'{f}: ((x >> {i * 5 + 1}u64) & 1023u64).wrapping_to_i64()' for i, f in enumerate(fields))
    init_rs = ', '.join(f'{f}: ((x >> {i * 5 + 1}u64) & 1023u64) as i64' for i, f in enumerate(fields))
    total = ' + '.join(f'self.{f} * {r.randrange(2, 90)}' for f in fields)
    step = arith(r, 'x', 2)
    key, limit = r.choice(fields), r.randrange(100, 900)
    change = [f'if self.{f} > {r.randrange(100, 900)} {{ self.{f} -= by }} else {{ self.{f} += {r.randrange(1, 9)} }}' for f in fields]
    pado = f'''@derive(Clone)
type Record{n} {{
    name: String,
{join([f + ': i64,' for f in fields], 4)}
}}

impl Record{n} {{
    fn total(self) -> i64 {{
        {total}
    }}

    fn change(inout self, by: i64) {{
{join(change, 8)}
    }}

    fn is_large(self) -> bool {{
        self.{key} > {limit} && self.total() > 0
    }}
}}

fn make_records{n}(seed: u64, count: usize) -> List[Record{n}] {{
    var out = List[Record{n}].new()
    var x = seed
    for i in 0usize..count {{
{join(step, 8)}
        out.push(Record{n}(name: f"r{{i}}-{{x & 255u64}}".to_string(), {init_pado}))
    }}
    out
}}

fn run{n}(seed: u64) -> u64 {{
    var all = make_records{n}(seed, 24usize)
    for i in 0usize..all.len() {{
        all[i].change(i.wrapping_to_i64())
    }}
    all.sort_by_key(fn(p: Record{n}) => p.{key})
    var sum = 0
    var names = 0usize
    for p in all {{
        if p.is_large() {{
            sum += p.total()
            names += p.name.byte_len()
        }} else {{
            sum -= p.{key}
        }}
    }}
    sum.wrapping_to_u64().wrapping_add(names.to_u64())
}}
'''
    rs = f'''#[derive(Clone)]
struct Record{n} {{
    name: String,
{join([f + ': i64,' for f in fields], 4)}
}}

impl Record{n} {{
    fn total(&self) -> i64 {{
        {total}
    }}

    fn change(&mut self, by: i64) {{
{join(change, 8)}
    }}

    fn is_large(&self) -> bool {{
        self.{key} > {limit} && self.total() > 0
    }}
}}

fn make_records{n}(seed: u64, count: usize) -> Vec<Record{n}> {{
    let mut out = Vec::new();
    let mut x = seed;
    for i in 0..count {{
{rust_lines(step, 8)}
        out.push(Record{n} {{ name: format!("r{{}}-{{}}", i, x & 255u64), {init_rs} }});
    }}
    out
}}

fn run{n}(seed: u64) -> u64 {{
    let mut all = make_records{n}(seed, 24);
    for i in 0..all.len() {{
        all[i].change(i as i64);
    }}
    all.sort_by_key(|p| p.{key});
    let mut sum = 0i64;
    let mut names = 0usize;
    for p in &all {{
        if p.is_large() {{
            sum += p.total();
            names += p.name.len();
        }} else {{
            sum -= p.{key};
        }}
    }}
    (sum as u64).wrapping_add(names as u64)
}}
'''
    return pado, rs


def machine(r, n):
    arms = r.randrange(5, 12)
    names = [f'{w}{i}' for i, w in enumerate(r.choices(['Add', 'Mul', 'Shift', 'Swap', 'Mix', 'Keep', 'Turn'], k=arms))]
    bodies = [r.choice([
        ('acc = acc.wrapping_add(v)', 1), ('acc = acc.wrapping_mul(v | 1u64)', 1), ('acc = acc ^ (v << 3u64)', 1),
        ('acc = (acc >> (v & 15u64)) ^ v', 1), ('other = other.wrapping_add(acc) ^ v', 1), ('acc = acc.wrapping_sub(other)', 0),
        ('other = (other >> 7u64) ^ acc', 0)]) for _ in names]
    make = [f'if k == {i}u64 {{ return Op{n}@{name}{"(x >> 9u64)" if has else ""} }}' for i, (name, (_, has)) in enumerate(zip(names, bodies))]
    step = arith(r, 'x', 2)
    pado = f'''enum Op{n} {{
{join([name + ('(u64)' if has else '') + ',' for name, (_, has) in zip(names, bodies)], 4)}
    Stop,
}}

fn decode{n}(x: u64) -> Op{n} {{
    let k = x % {arms + 1}u64
{join([m.replace('@', '.') for m in make], 4)}
    Op{n}.Stop
}}

fn execute{n}(code: List[Op{n}], start: u64) -> u64 {{
    var acc = start
    var other = {r.randrange(1, 9999)}u64
    for op in code {{
        match op {{
{join([f'Op{n}.{name}{"(v)" if has else ""} => {{ {body} }}' for name, (body, has) in zip(names, bodies)], 12)}
            Op{n}.Stop => {{ acc = acc.wrapping_add(1u64) }}
        }}
    }}
    acc ^ other
}}

fn run{n}(seed: u64) -> u64 {{
    var code = List[Op{n}].new()
    var x = seed
    for _ in 0usize..40usize {{
{join(step, 8)}
        code.push(decode{n}(x))
    }}
    execute{n}(code, seed)
}}
'''
    rs = f'''enum Op{n} {{
{join([name + ('(u64)' if has else '') + ',' for name, (_, has) in zip(names, bodies)], 4)}
    Stop,
}}

fn decode{n}(x: u64) -> Op{n} {{
    let k = x % {arms + 1}u64;
{join([m.replace('@', '::') for m in make], 4)}
    Op{n}::Stop
}}

fn execute{n}(code: &[Op{n}], start: u64) -> u64 {{
    let mut acc = start;
    let mut other = {r.randrange(1, 9999)}u64;
    for op in code {{
        match *op {{
{join([f'Op{n}::{name}{"(v)" if has else ""} => {{ {body} }}' for name, (body, has) in zip(names, bodies)], 12)}
            Op{n}::Stop => {{ acc = acc.wrapping_add(1u64) }}
        }}
    }}
    acc ^ other
}}

fn run{n}(seed: u64) -> u64 {{
    let mut code = Vec::new();
    let mut x = seed;
    for _ in 0..40 {{
{rust_lines(step, 8)}
        code.push(decode{n}(x));
    }}
    execute{n}(&code, seed)
}}
'''
    # The random start of `other` must be the same in both.
    start = pado[pado.index('var other = ') + 12:].split('\n')[0]
    at = rs.index('let mut other = ') + 16
    return pado, rs[:at] + start + rs[rs.index(';', at):]


def words(r, n):
    text = ' '.join(r.choice(['alpha', 'beta', 'gamma', 'delta', 'eps', 'zeta', 'eta', 'theta', 'iota']) + str(r.randrange(4)) for _ in range(r.randrange(12, 30)))
    least = r.randrange(1, 4)
    step = arith(r, 'h', 2)
    pado = f'''fn hash_word{n}(word: Str) -> u64 {{
    var h = {r.randrange(1, 1 << 30)}u64
    for b in word.as_bytes() {{
        h = (h ^ b.to_u64()).wrapping_mul(1099511628211u64)
    }}
{join(step, 4)}
    h
}}

fn count_words{n}(text: Str) -> Map[String, i64] {{
    var counts = Map[String, i64].new()
    for w in text.split(" ") {{
        if w.byte_len() > 0usize {{
            counts.update(w.to_string(), 0, fn(c) => c + 1)
        }}
    }}
    counts
}}

fn run{n}(seed: u64) -> u64 {{
    let counts = count_words{n}("{text}")
    var sum = seed
    for (word, count) in counts.iter() {{
        if count >= {least} {{
            sum = sum.wrapping_add(hash_word{n}(word.as_str()).wrapping_mul(count.wrapping_to_u64()))
        }}
    }}
    match counts.get("alpha1") {{
        Some(c) => {{ sum = sum.wrapping_add(c.wrapping_to_u64()) }}
        None => {{ sum = sum ^ 5u64 }}
    }}
    sum
}}
'''
    start = pado[pado.index('var h = ') + 8:].split('\n')[0]
    rs = f'''fn hash_word{n}(word: &str) -> u64 {{
    let mut h = {start};
    for &b in word.as_bytes() {{
        h = (h ^ b as u64).wrapping_mul(1099511628211u64);
    }}
{rust_lines(step, 4)}
    h
}}

fn count_words{n}(text: &str) -> HashMap<String, i64> {{
    let mut counts: HashMap<String, i64> = HashMap::new();
    for w in text.split(' ') {{
        if w.len() > 0 {{
            *counts.entry(w.to_string()).or_insert(0) += 1;
        }}
    }}
    counts
}}

fn run{n}(seed: u64) -> u64 {{
    let counts = count_words{n}("{text}");
    let mut sum = seed;
    for (word, &count) in counts.iter() {{
        if count >= {least} {{
            sum = sum.wrapping_add(hash_word{n}(word.as_str()).wrapping_mul(count as u64));
        }}
    }}
    match counts.get("alpha1") {{
        Some(&c) => {{ sum = sum.wrapping_add(c as u64) }}
        None => {{ sum = sum ^ 5u64 }}
    }}
    sum
}}
'''
    return pado, rs


def table(r, n):
    a, b, c = r.randrange(1, 4), r.randrange(1, 4), r.randrange(1, 5)
    size = r.randrange(16, 60)
    pado = f'''fn distance{n}(xs: Slice[u8], ys: Slice[u8]) -> i64 {{
    var row = List[i64].with_capacity(ys.len() + 1usize)
    for j in 0usize..ys.len() + 1usize {{
        row.push(j.wrapping_to_i64() * {a})
    }}
    for i in 0usize..xs.len() {{
        var before = row[checked 0usize]
        row[checked 0usize] = i.wrapping_to_i64() * {b} + {b}
        for j in 0usize..ys.len() {{
            let old = row[checked j + 1usize]
            let same = if xs[i] == ys[j] {{ before }} else {{ before + {c} }}
            let left = row[checked j] + {a}
            let up = old + {b}
            var best = same
            if left < best {{ best = left }}
            if up < best {{ best = up }}
            row[checked j + 1usize] = best
            before = old
        }}
    }}
    row[checked ys.len()]
}}

fn run{n}(seed: u64) -> u64 {{
    var xs = List[u8].new()
    var ys = List[u8].new()
    for i in 0u64..{size}u64 {{
        xs.push(((seed >> (i & 31u64)) & 3u64).wrapping_to_u8())
        ys.push(((seed.wrapping_mul(i + 3u64) >> 11u64) & 3u64).wrapping_to_u8())
    }}
    distance{n}(xs[..], ys[..]).wrapping_to_u64()
}}
'''
    rs = f'''fn distance{n}(xs: &[u8], ys: &[u8]) -> i64 {{
    let mut row: Vec<i64> = Vec::with_capacity(ys.len() + 1);
    for j in 0..ys.len() + 1 {{
        row.push(j as i64 * {a});
    }}
    for i in 0..xs.len() {{
        let mut before = row[0];
        row[0] = i as i64 * {b} + {b};
        for j in 0..ys.len() {{
            let old = row[j + 1];
            let same = if xs[i] == ys[j] {{ before }} else {{ before + {c} }};
            let left = row[j] + {a};
            let up = old + {b};
            let mut best = same;
            if left < best {{ best = left }}
            if up < best {{ best = up }}
            row[j + 1] = best;
            before = old;
        }}
    }}
    row[ys.len()]
}}

fn run{n}(seed: u64) -> u64 {{
    let mut xs: Vec<u8> = Vec::new();
    let mut ys: Vec<u8> = Vec::new();
    for i in 0u64..{size}u64 {{
        xs.push(((seed >> (i & 31)) & 3) as u8);
        ys.push(((seed.wrapping_mul(i + 3) >> 11) & 3) as u8);
    }}
    distance{n}(&xs[..], &ys[..]) as u64
}}
'''
    return pado, rs


def chains(r, n):
    parts_pado, parts_rs = [], []
    for i in range(r.randrange(2, 5)):
        m, a, least, take = r.randrange(2, 40), r.randrange(1, 99), r.randrange(50, 900), r.randrange(5, 30)
        parts_pado += [f'let s{i} = xs.iter().map(fn(x) => x * {m} + {a}).filter(fn(x) => x > {least}).take({take}usize).sum()',
                     f'sum = sum ^ s{i}.wrapping_to_u64()']
        parts_rs += [f'let s{i}: i64 = xs.iter().map(|x| x * {m} + {a}).filter(|x| *x > {least}).take({take}).sum();',
                     f'sum = sum ^ s{i} as u64;']
    k, d = r.randrange(2, 9), r.randrange(100, 900)
    pado = f'''fn run{n}(seed: u64) -> u64 {{
    var xs = List[i64].new()
    for i in 0u64..48u64 {{
        xs.push((seed.wrapping_mul(i + {k}u64) & 1023u64).wrapping_to_i64())
    }}
    var sum = 0u64
{join(parts_pado, 4)}
    let large: List[i64] = xs.iter().filter(fn(x) => x > {d}).map(fn(x) => x - {d}).collect()
    for (i, v) in large.iter().enumerate() {{
        sum = sum.wrapping_add((i.wrapping_to_i64() * v).wrapping_to_u64())
    }}
    xs.sort()
    xs.retain(fn(x) => x >= {d // 2})
    sum.wrapping_add(xs.len().to_u64())
}}
'''
    rs = f'''fn run{n}(seed: u64) -> u64 {{
    let mut xs: Vec<i64> = Vec::new();
    for i in 0u64..48 {{
        xs.push((seed.wrapping_mul(i + {k}) & 1023) as i64);
    }}
    let mut sum = 0u64;
{join(parts_rs, 4)}
    let large: Vec<i64> = xs.iter().filter(|x| **x > {d}).map(|x| x - {d}).collect();
    for (i, v) in large.iter().enumerate() {{
        sum = sum.wrapping_add((i as i64 * v) as u64);
    }}
    xs.sort();
    xs.retain(|x| *x >= {d // 2});
    sum.wrapping_add(xs.len() as u64)
}}
'''
    return pado, rs


def settings(r, n):
    keys = [f'{w}{i}' for i, w in enumerate(r.sample(['width', 'height', 'depth', 'speed', 'limit', 'retry', 'port'], r.randrange(3, 6)))]
    text = ';'.join(f'{k}={r.randrange(1, 9999)}' for k in keys) + r.choice(['', ';width', ';speed=x', ';unknown=4'])
    check = r.randrange(100, 5000)
    pado = f'''type Settings{n} {{
{join([k + ': i64,' for k in keys], 4)}
}}

fn read_setting{n}(inout to: Settings{n}, key: Str, value: Str) -> Result[(), i64] {{
    let v = match value.try_parse_i64() {{
        Some(v) => v,
        None => return Err(1),
    }}
{join([f'if key == "{k}" {{{chr(10)}        to.{k} = v{chr(10)}        return Ok(()){chr(10)}    }}' for k in keys], 4)}
    Err(2)
}}

fn read_settings{n}(text: Str) -> Result[Settings{n}, i64] {{
    var out = Settings{n}({', '.join(f'{k}: 0' for k in keys)})
    for part in text.split(";") {{
        var sides = part.split("=")
        match sides.next() {{
            Some(key) => {{
                match sides.next() {{
                    Some(value) => {{ read_setting{n}(&out, key, value)? }}
                    None => {{ return Err(3) }}
                }}
            }}
            None => {{ return Err(4) }}
        }}
    }}
    if out.{keys[0]} > {check} {{
        return Err(out.{keys[0]})
    }}
    Ok(out)
}}

fn run{n}(seed: u64) -> u64 {{
    match read_settings{n}("{text}") {{
        Ok(s) => seed ^ ({' + '.join('s.' + k for k in keys)}).wrapping_to_u64(),
        Err(e) => seed.wrapping_add(e.wrapping_to_u64()),
    }}
}}
'''
    rs = f'''struct Settings{n} {{
{join([k + ': i64,' for k in keys], 4)}
}}

fn read_setting{n}(to: &mut Settings{n}, key: &str, value: &str) -> Result<(), i64> {{
    let v = match value.parse::<i64>() {{
        Ok(v) => v,
        Err(_) => return Err(1),
    }};
{join([f'if key == "{k}" {{{chr(10)}        to.{k} = v;{chr(10)}        return Ok(());{chr(10)}    }}' for k in keys], 4)}
    Err(2)
}}

fn read_settings{n}(text: &str) -> Result<Settings{n}, i64> {{
    let mut out = Settings{n} {{ {', '.join(f'{k}: 0' for k in keys)} }};
    for part in text.split(';') {{
        let mut sides = part.split('=');
        match sides.next() {{
            Some(key) => {{
                match sides.next() {{
                    Some(value) => {{ read_setting{n}(&mut out, key, value)? }}
                    None => {{ return Err(3) }}
                }}
            }}
            None => {{ return Err(4) }}
        }}
    }}
    if out.{keys[0]} > {check} {{
        return Err(out.{keys[0]});
    }}
    Ok(out)
}}

fn run{n}(seed: u64) -> u64 {{
    match read_settings{n}("{text}") {{
        Ok(s) => seed ^ ({' + '.join('s.' + k for k in keys)}) as u64,
        Err(e) => seed.wrapping_add(e as u64),
    }}
}}
'''
    return pado, rs


def floats(r, n):
    a, b, c = (f'{r.randrange(1, 900) / 100}' for _ in range(3))
    size = r.randrange(20, 80)
    pado = f'''type Stats{n} {{ mean: f64, spread: f64, top: f64 }}

fn measure{n}(xs: Slice[f64]) -> Stats{n} {{
    var sum = 0.0
    var top = 0.0
    for x in xs {{
        sum += x
        if x > top {{ top = x }}
    }}
    let mean = sum / xs.len().wrapping_to_f64()
    var spread = 0.0
    for x in xs {{
        let d = x - mean
        spread += d * d * {a}
    }}
    Stats{n}(mean: mean, spread: spread, top: top)
}}

fn smooth{n}(xs: Slice[f64], ys: SliceMut[f64]) {{
    if ys.len() == xs.len() && xs.len() >= 2usize {{
        for i in 1usize..xs.len() {{
            ys[i] = xs[i - 1usize] * {b} + xs[i] * {c}
        }}
    }}
}}

fn run{n}(seed: u64) -> u64 {{
    var xs = List[f64].new()
    for i in 0u64..{size}u64 {{
        xs.push((seed.wrapping_mul(i + 1u64) & 4095u64).wrapping_to_f64() * 0.25)
    }}
    var ys = List[f64].filled(xs.len(), 0.0)
    smooth{n}(xs[..], ys.as_slice_mut())
    let s = measure{n}(ys[..])
    if s.top > s.mean && s.spread > 1.0 {{ seed ^ 77u64 }} else {{ seed ^ 99u64 }}
}}
'''
    rs = f'''struct Stats{n} {{ mean: f64, spread: f64, top: f64 }}

fn measure{n}(xs: &[f64]) -> Stats{n} {{
    let mut sum = 0.0;
    let mut top = 0.0;
    for &x in xs {{
        sum += x;
        if x > top {{ top = x }}
    }}
    let mean = sum / xs.len() as f64;
    let mut spread = 0.0;
    for x in xs {{
        let d = x - mean;
        spread += d * d * {a};
    }}
    Stats{n} {{ mean, spread, top }}
}}

fn smooth{n}(xs: &[f64], ys: &mut [f64]) {{
    if ys.len() == xs.len() && xs.len() >= 2 {{
        for i in 1..xs.len() {{
            ys[i] = xs[i - 1] * {b} + xs[i] * {c};
        }}
    }}
}}

fn run{n}(seed: u64) -> u64 {{
    let mut xs: Vec<f64> = Vec::new();
    for i in 0u64..{size} {{
        xs.push((seed.wrapping_mul(i + 1) & 4095) as f64 * 0.25);
    }}
    let mut ys = vec![0.0; xs.len()];
    smooth{n}(&xs[..], &mut ys[..]);
    let s = measure{n}(&ys[..]);
    if s.top > s.mean && s.spread > 1.0 {{ seed ^ 77u64 }} else {{ seed ^ 99u64 }}
}}
'''
    return pado, rs


def shapes(r, n):
    a, b, c, d = (r.randrange(2, 99) for _ in range(4))
    pado = f'''trait Cost{n} {{
    fn cost(self) -> i64
    fn twice(self) -> i64 {{
        self.cost() * 2 + {a}
    }}
}}

type Box{n} {{ w: i64, h: i64 }}
type Line{n} {{ len: i64 }}

impl Cost{n} for Box{n} {{
    fn cost(self) -> i64 {{
        self.w * self.h * {b}
    }}
}}

impl Cost{n} for Line{n} {{
    fn cost(self) -> i64 {{
        if self.len > {c} {{ self.len - {c} }} else {{ {d} }}
    }}
}}

fn sum_costs{n}[T: Cost{n}](all: List[T]) -> i64 {{
    var sum = 0
    for one in all {{
        sum += one.twice() - one.cost()
    }}
    sum
}}

fn run{n}(seed: u64) -> u64 {{
    var boxes = List[Box{n}].new()
    var lines = List[Line{n}].new()
    for i in 0u64..20u64 {{
        let v = ((seed >> i) & 127u64).wrapping_to_i64()
        if v & 1 == 0 {{
            boxes.push(Box{n}(w: v, h: v + {a}))
        }} else {{
            lines.push(Line{n}(len: v))
        }}
    }}
    (sum_costs{n}(boxes) ^ sum_costs{n}(lines)).wrapping_to_u64()
}}
'''
    rs = f'''trait Cost{n} {{
    fn cost(&self) -> i64;
    fn twice(&self) -> i64 {{
        self.cost() * 2 + {a}
    }}
}}

struct Box{n} {{ w: i64, h: i64 }}
struct Line{n} {{ len: i64 }}

impl Cost{n} for Box{n} {{
    fn cost(&self) -> i64 {{
        self.w * self.h * {b}
    }}
}}

impl Cost{n} for Line{n} {{
    fn cost(&self) -> i64 {{
        if self.len > {c} {{ self.len - {c} }} else {{ {d} }}
    }}
}}

fn sum_costs{n}<T: Cost{n}>(all: &[T]) -> i64 {{
    let mut sum = 0;
    for one in all {{
        sum += one.twice() - one.cost();
    }}
    sum
}}

fn run{n}(seed: u64) -> u64 {{
    let mut boxes = Vec::new();
    let mut lines = Vec::new();
    for i in 0u64..20 {{
        let v = ((seed >> i) & 127) as i64;
        if v & 1 == 0 {{
            boxes.push(Box{n} {{ w: v, h: v + {a} }});
        }} else {{
            lines.push(Line{n} {{ len: v }});
        }}
    }}
    (sum_costs{n}(&boxes) ^ sum_costs{n}(&lines)) as u64
}}
'''
    return pado, rs


def report(r, n):
    lines = [(r.choice(['id', 'state', 'part', 'cell']) + str(i), r.randrange(1, 60), r.randrange(2, 99)) for i in range(r.randrange(3, 8))]
    pado = f'''fn write_report{n}(inout out: String, v: u64) {{
{join([f'out.write_format(f"{w}={{(v >> {s % 32}u64) % {m}u64}},")' for w, s, m in lines], 4)}
}}

fn run{n}(seed: u64) -> u64 {{
    var out = String.new()
    for i in 0u64..6u64 {{
        write_report{n}(&out, seed.wrapping_mul(i + 1u64))
        if out.byte_len() > 400usize {{
            out.push_str("cut")
            break
        }}
    }}
    var h = 7u64
    for b in out.as_bytes() {{
        h = h.wrapping_mul(31u64).wrapping_add(b.to_u64())
    }}
    h
}}
'''
    rs = f'''fn write_report{n}(out: &mut String, v: u64) {{
{join([f'write!(out, "{w}={{}},", (v >> {s % 32}u64) % {m}u64).unwrap();' for w, s, m in lines], 4)}
}}

fn run{n}(seed: u64) -> u64 {{
    let mut out = String::new();
    for i in 0u64..6 {{
        write_report{n}(&mut out, seed.wrapping_mul(i + 1));
        if out.len() > 400 {{
            out.push_str("cut");
            break;
        }}
    }}
    let mut h = 7u64;
    for &b in out.as_bytes() {{
        h = h.wrapping_mul(31).wrapping_add(b as u64);
    }}
    h
}}
'''
    return pado, rs


def rules(r, n):
    count = r.randrange(6, 16)
    small = [arith(r, 'x', r.randrange(2, 7)) for _ in range(count)]
    conds = [(r.randrange(1, 64), r.randrange(0, count), r.randrange(0, count)) for _ in range(r.randrange(5, 14))]
    pado = '\n'.join(f'''fn rule{n}_{i}(start: u64) -> u64 {{
    var x = start
{join(s, 4)}
    x
}}
''' for i, s in enumerate(small))
    rs = '\n'.join(f'''fn rule{n}_{i}(start: u64) -> u64 {{
    let mut x = start;
{rust_lines(s, 4)}
    x
}}
''' for i, s in enumerate(small))
    body = [f'if (x & {m}u64) > {m // 2}u64 {{ x = rule{n}_{a}(x) }} else {{ x = rule{n}_{b}(x) }}' for m, a, b in conds]
    pado += f'''
fn run{n}(seed: u64) -> u64 {{
    var x = seed
    for _ in 0usize..5usize {{
{join(body, 8)}
    }}
    x
}}
'''
    rs += f'''
fn run{n}(seed: u64) -> u64 {{
    let mut x = seed;
    for _ in 0..5 {{
{rust_lines(body, 8)}
    }}
    x
}}
'''
    return pado, rs


PARTS = [records, machine, words, table, chains, settings, floats, shapes, report, rules]


def generate(out, lines):
    r = random.Random(1)
    shutil.rmtree(out, ignore_errors=True)
    os.makedirs(f'{out}/pado')
    os.makedirs(f'{out}/rust/src')
    files, total, n = [], 0, 0
    while total < lines:
        pado, rs, runs, size = [], [], [], 0
        while size < min(FILE_LINES, lines):
            if n % len(PARTS) == 0:
                order = r.sample(PARTS, len(PARTS))
            k, s = order[n % len(PARTS)](r, n)
            pado.append(k)
            rs.append(s)
            runs.append(n)
            size += k.count('\n') + 1
            n += 1
        name = f'part{len(files)}'
        pado.append('pub fn run(seed: u64) -> u64 {\n    var x = seed\n' + ''.join(f'    x = x.wrapping_mul(31u64) ^ run{i}(x)\n' for i in runs) + '    x\n}\n')
        rs.append('pub fn run(seed: u64) -> u64 {\n    let mut x = seed;\n' + ''.join(f'    x = x.wrapping_mul(31u64) ^ run{i}(x);\n' for i in runs) + '    x\n}\n')
        with open(f'{out}/pado/{name}.pa', 'w', encoding='utf-8', newline='\n') as f:
            f.write('\n'.join(pado))
        with open(f'{out}/rust/src/{name}.rs', 'w', encoding='utf-8', newline='\n') as f:
            f.write('use std::collections::HashMap;\nuse std::fmt::Write;\n\n' + '\n'.join(rs))
        files.append(name)
        total += size
    with open(f'{out}/pado/main.pa', 'w', encoding='utf-8', newline='\n') as f:
        f.write(''.join(f'use {m}\n' for m in files) + '\nfn main() {\n    let io = BlockingIo.new()\n    var x = io.args().len().to_u64()\n'
                + ''.join(f'    x = {m}.run(x)\n    io.println(f"{{x}}")\n' for m in files) + '}\n')
    with open(f'{out}/rust/src/main.rs', 'w', encoding='utf-8', newline='\n') as f:
        f.write('#![allow(unused_imports, unused_parens, dead_code)]\n' + ''.join(f'mod {m};\n' for m in files)
                + '\nfn main() {\n    let mut x = std::env::args().len() as u64;\n'
                + ''.join(f'    x = {m}::run(x);\n    println!("{{}}", x);\n' for m in files) + '}\n')
    with open(f'{out}/rust/Cargo.toml', 'w', encoding='utf-8', newline='\n') as f:
        f.write('[package]\nname = "big"\nversion = "0.1.0"\nedition = "2024"\n\n[workspace]\n')
    print(f'{out}: {total} lines in {len(files)} files')


class Memory(ctypes.Structure):
    _fields_ = [('cb', wintypes.DWORD), ('faults', wintypes.DWORD)] + [(f'n{i}', ctypes.c_size_t) for i in range(8)]


class Limits(ctypes.Structure):
    _fields_ = [('times', ctypes.c_int64 * 2), ('flags', wintypes.DWORD), ('sizes', ctypes.c_size_t * 2), ('active', wintypes.DWORD),
                ('affinity', ctypes.c_size_t), ('classes', wintypes.DWORD * 2), ('io', ctypes.c_uint64 * 6),
                ('process', ctypes.c_size_t), ('job', ctypes.c_size_t), ('peak_process', ctypes.c_size_t), ('peak_job', ctypes.c_size_t)]


def timed(cmd, cwd=None):
    """Wall time in seconds, and the peak of the committed memory of the largest process in MiB."""
    kernel32 = ctypes.WinDLL('kernel32')
    kernel32.CreateJobObjectW.restype = wintypes.HANDLE
    kernel32.AssignProcessToJobObject.argtypes = [wintypes.HANDLE, wintypes.HANDLE]
    kernel32.QueryInformationJobObject.argtypes = [wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD, ctypes.c_void_p]
    kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
    job = kernel32.CreateJobObjectW(None, None)
    start = time.perf_counter()
    p = subprocess.Popen(cmd, cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    kernel32.AssignProcessToJobObject(job, int(p._handle))
    text = p.communicate()[0]
    wall = time.perf_counter() - start
    if p.returncode:
        sys.exit(f'{cmd} failed with {p.returncode}:\n{text.decode("utf-8", "replace")[-4000:]}')
    limits = Limits()
    kernel32.QueryInformationJobObject(job, 9, ctypes.byref(limits), ctypes.sizeof(limits), None)
    kernel32.CloseHandle(job)
    return wall, limits.peak_process / (1 << 20)


def compare(base, rounds, compilers, sizes):
    for size in sizes:
        root = os.path.abspath(f'{base}/{size}')
        names = [c.partition('=')[2] or c for c in compilers] + ['cargo']
        results = {name: [] for name in names}
        outputs = set()
        for i in range(rounds):
            for at in range(len(names)) if i % 2 == 0 else reversed(range(len(names))):
                name = names[at]
                exe = f'{root}/{name}.exe'.replace('cargo.exe', 'rust/target/release/big.exe') if name == 'cargo' else f'{root}/out{at}.exe'
                if name == 'cargo':
                    shutil.rmtree(f'{root}/rust/target', ignore_errors=True)
                    results[name].append(timed(['cargo', 'build', '--release', '--offline'], f'{root}/rust'))
                else:
                    pado = os.path.abspath(compilers[at].partition('=')[0])
                    results[name].append(timed([pado, 'build', f'{root}/pado/main.pa', '-o', exe]))
                outputs.add(subprocess.run([exe], capture_output=True).stdout.replace(b'\r', b''))
        rust = sorted(t for t, _ in results['cargo'])[rounds // 2]
        for name, all in results.items():
            times = sorted(t for t, _ in all)
            mid = times[rounds // 2]
            print(f'{size} {name}: min {times[0]:.2f} mid {mid:.2f} s, Rust / this {rust / mid:.2f}, peak {max(m for _, m in all):.0f} MiB', flush=True)
        print(f'{size}: ' + ('same output' if len(outputs) == 1 else 'DIFFERENT OUTPUT'), flush=True)


def change_function(root, number):
    """Puts a new constant into a function of the second file, in both languages."""
    for file, line in [('pado/part1.pa', r'(row\.push\(j\.wrapping_to_i64\(\) \* )\d+'), ('rust/src/part1.rs', r'(row\.push\(j as i64 \* )\d+')]:
        with open(f'{root}/{file}', encoding='utf-8') as f:
            text, found = re.subn(line, rf'\g<1>{number}', f.read(), count=1)
        if not found:
            sys.exit(f'{root}/{file} has no line to change')
        with open(f'{root}/{file}', 'w', encoding='utf-8', newline='\n') as f:
            f.write(text)


def compare_edits(base, rounds, compilers, sizes):
    for size in sizes:
        root = os.path.abspath(f'{base}/{size}')
        rust = f'{root}/rust'
        jobs = {('build', 'cargo'): ['cargo', 'build', '--release', '--offline'], ('check', 'cargo'): ['cargo', 'check', '--offline']}
        exes = [f'{rust}/target/release/big.exe']
        for at, compiler in enumerate(compilers):
            path, _, label = compiler.partition('=')
            exes.append(f'{root}/out{at}.exe')
            jobs['build', label or path] = [os.path.abspath(path), 'build', f'{root}/pado/main.pa', '-o', exes[-1]]
            jobs['check', label or path] = [os.path.abspath(path), 'check', f'{root}/pado/main.pa']
        names = list(jobs)
        results = {name: [] for name in names}
        same = True
        for i in range(rounds + 1):
            change_function(root, 1000 + i)
            for name in names if i % 2 == 0 else reversed(names):
                wall = timed(jobs[name], rust)[0]
                # The first is not after an edit.
                if i:
                    results[name].append(wall)
            same &= len({subprocess.run([exe], capture_output=True).stdout.replace(b'\r', b'') for exe in exes}) == 1
        middle = {name: sorted(all)[rounds // 2] for name, all in results.items()}
        for (what, name), all in results.items():
            mid = middle[what, name]
            print(f'{size} {what} {name}: min {min(all):.2f} mid {mid:.2f} s, Rust / this {middle[what, "cargo"] / mid:.2f}', flush=True)
        print(f'{size}: ' + ('same output' if same else 'DIFFERENT OUTPUT'), flush=True)


if __name__ == '__main__':
    match sys.argv[1:]:
        case ['gen', out, *sizes] if sizes:
            for size in sizes:
                generate(f'{out}/{size}', int(size))
        case ['time', base, rounds, *rest] if '--' in rest:
            at = rest.index('--')
            compare(base, int(rounds), rest[:at], rest[at + 1:])
        case ['edit', base, rounds, *rest] if '--' in rest:
            at = rest.index('--')
            compare_edits(base, int(rounds), rest[:at], rest[at + 1:])
        case _:
            sys.exit(__doc__)
