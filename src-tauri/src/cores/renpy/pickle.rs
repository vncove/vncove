//! A small, read-only reader for Python's pickle format.
//!
//! Ren'Py stores three things VNCove wants as pickles: compiled scripts (`.rpyc`), the index of
//! `.rpa` archives, and the `persistent` file that records which scenes the reader has seen.
//! None of them can be read without Python, so this module turns a pickle into a plain value
//! tree. It never runs anything: classes are recorded by name, never imported or called.
//!
//! Supports protocols 0 to 5 (every opcode Ren'Py 6 to 8 writes). Unknown opcodes, extension
//! registries and out-of-band buffers stop the read with an error rather than guessing.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// A value read from a pickle. Containers are shared because pickles reference the same
/// object from several places, and are filled in after they are first referenced.
#[derive(Debug, Clone)]
pub enum Value {
    None,
    Bool(bool),
    Int(i64),
    /// An integer too large for `i64`, kept as its little-endian two's-complement bytes.
    BigInt(Vec<u8>),
    Float(f64),
    Str(String),
    Bytes(Vec<u8>),
    List(Rc<RefCell<Items>>),
    Tuple(Rc<Items>),
    Dict(Rc<RefCell<Entries>>),
    Set(Rc<RefCell<Items>>),
    /// A class or function reference (`module.name`), as it was named in the pickle.
    Global(Rc<(String, String)>),
    /// An instance of a class VNCove does not model.
    Object(Rc<RefCell<Object>>),
}

/// The values in a container. A file can nest containers millions deep, and freeing them the
/// usual way, each from within the one around it, would overflow the stack.
#[derive(Debug, Default, Clone)]
pub struct Items(Vec<Value>);

#[derive(Debug, Default, Clone)]
pub struct Entries(Vec<(Value, Value)>);

impl std::ops::Deref for Items {
    type Target = Vec<Value>;
    fn deref(&self) -> &Vec<Value> {
        &self.0
    }
}

impl std::ops::DerefMut for Items {
    fn deref_mut(&mut self) -> &mut Vec<Value> {
        &mut self.0
    }
}

impl std::ops::Deref for Entries {
    type Target = Vec<(Value, Value)>;
    fn deref(&self) -> &Vec<(Value, Value)> {
        &self.0
    }
}

impl std::ops::DerefMut for Entries {
    fn deref_mut(&mut self) -> &mut Vec<(Value, Value)> {
        &mut self.0
    }
}

impl Drop for Items {
    fn drop(&mut self) {
        release(std::mem::take(&mut self.0));
    }
}

impl Drop for Entries {
    fn drop(&mut self) {
        release(std::mem::take(&mut self.0).into_iter().flat_map(|(k, v)| [k, v]).collect());
    }
}

thread_local! {
    static RELEASED: RefCell<Option<Vec<Value>>> = const { RefCell::new(None) };
}

/// Free values one after another. Containers freed on the way add their contents to the queue.
fn release(values: Vec<Value>) {
    if values.is_empty() {
        return;
    }
    let first = RELEASED.with_borrow_mut(|queue| match queue {
        Some(queue) => {
            queue.extend(values);
            false
        }
        None => {
            *queue = Some(values);
            true
        }
    });
    if first {
        while let Some(value) = RELEASED.with_borrow_mut(|queue| queue.as_mut().and_then(Vec::pop)) {
            drop(value);
        }
        RELEASED.set(None);
    }
}

#[derive(Debug, Default)]
pub struct Object {
    pub module: String,
    pub class: String,
    /// Constructor arguments (`REDUCE` / `NEWOBJ`).
    pub args: Items,
    /// What `__setstate__` would receive (`BUILD`). One value at most.
    state: Items,
    /// Items appended to an instance of a `list` subclass.
    pub items: Items,
    /// Entries set on an instance of a `dict` subclass.
    pub entries: Entries,
}

impl Object {
    pub fn state(&self) -> Option<&Value> {
        self.state.first()
    }
}

/// How many wrappers, such as `PyExpr(PyExpr("x"))`, are looked through for a value.
const MAX_WRAPPERS: usize = 16;

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    /// Text held by a `str` or by a `str` subclass instance (Ren'Py's `PyExpr`).
    pub fn text(&self) -> Option<String> {
        self.text_within(MAX_WRAPPERS)
    }

    fn text_within(&self, depth: usize) -> Option<String> {
        match self {
            Value::Str(s) => Some(s.clone()),
            Value::Bytes(b) => Some(String::from_utf8_lossy(b).into_owned()),
            Value::Object(o) if depth > 0 => o.borrow().args.first().and_then(|a| a.text_within(depth - 1)),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            Value::Bool(b) => Some(*b as i64),
            _ => None,
        }
    }

    pub fn is_none(&self) -> bool {
        matches!(self, Value::None)
    }

    /// Items of a list, tuple, set or `list` subclass instance.
    pub fn items(&self) -> Vec<Value> {
        self.items_within(MAX_WRAPPERS)
    }

    fn items_within(&self, depth: usize) -> Vec<Value> {
        match self {
            Value::List(l) | Value::Set(l) => l.borrow().to_vec(),
            Value::Tuple(t) => t.to_vec(),
            Value::Object(o) => {
                let o = o.borrow();
                if !o.items.is_empty() || depth == 0 {
                    o.items.to_vec()
                } else {
                    o.args.first().map(|a| a.items_within(depth - 1)).unwrap_or_default()
                }
            }
            _ => Vec::new(),
        }
    }

    /// Entries of a dict or `dict` subclass instance.
    pub fn entries(&self) -> Vec<(Value, Value)> {
        self.entries_within(MAX_WRAPPERS)
    }

    fn entries_within(&self, depth: usize) -> Vec<(Value, Value)> {
        match self {
            Value::Dict(d) => d.borrow().to_vec(),
            Value::Object(o) => {
                let o = o.borrow();
                if !o.entries.is_empty() || depth == 0 {
                    o.entries.to_vec()
                } else {
                    o.args.first().map(|a| a.entries_within(depth - 1)).unwrap_or_default()
                }
            }
            _ => Vec::new(),
        }
    }

    /// What this value takes from the budget, not counting what is inside it. Text and bytes
    /// count by length, because taking one from the memo copies it.
    fn cost(&self) -> u64 {
        match self {
            Value::Str(s) => 1 + s.len() as u64 / 32,
            Value::Bytes(b) | Value::BigInt(b) => 1 + b.len() as u64 / 32,
            _ => 1,
        }
    }

    /// The cost with everything directly inside it, for a container made by copying.
    fn cost_of_copy(&self) -> u64 {
        let all = |values: &[Value]| values.iter().map(Value::cost).sum::<u64>();
        let pairs = |entries: &[(Value, Value)]| entries.iter().map(|(k, v)| k.cost() + v.cost()).sum::<u64>();
        self.cost()
            + match self {
                Value::List(l) | Value::Set(l) => all(&l.borrow()),
                Value::Tuple(t) => all(t),
                Value::Dict(d) => pairs(&d.borrow()),
                Value::Object(o) => all(&o.borrow().args),
                _ => 0,
            }
    }

    /// Look up a string key in a dict.
    pub fn get(&self, key: &str) -> Option<Value> {
        self.entries().into_iter().find(|(k, _)| k.as_str() == Some(key)).map(|(_, v)| v)
    }

    pub fn class_name(&self) -> Option<String> {
        match self {
            Value::Object(o) => Some(o.borrow().class.clone()),
            _ => None,
        }
    }

    /// An instance's attributes: its state dict, or the dicts inside a `(dict, slots)` state
    /// tuple, merged. Ren'Py's AST nodes use `__slots__`, so theirs arrive as `(None, {…})`.
    pub fn attr(&self, name: &str) -> Option<Value> {
        let Value::Object(o) = self else { return None };
        let state = o.borrow().state().cloned()?;
        match &state {
            Value::Tuple(parts) => parts.iter().find_map(|p| p.get(name)),
            other => other.get(name),
        }
    }
}

#[derive(Debug)]
pub struct PickleError(pub String);

impl std::fmt::Display for PickleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

fn err<T>(msg: impl Into<String>) -> Result<T, PickleError> {
    Err(PickleError(msg.into()))
}

/// Most values one pickle may create, with long text counting for more. Real files stay far
/// below it; a hostile one can't use up the memory.
const BUDGET: u64 = 10_000_000;

/// Decode a pickle. The result may contain itself, so walk it with a limit.
pub fn loads(data: &[u8]) -> Result<Value, PickleError> {
    Reader { data, pos: 0, stack: Vec::new(), marks: Vec::new(), memo: HashMap::new(), budget: BUDGET }.run()
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    stack: Vec<Value>,
    marks: Vec<usize>,
    memo: HashMap<u64, Value>,
    budget: u64,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], PickleError> {
        let end = self.pos.checked_add(n).filter(|e| *e <= self.data.len());
        match end {
            Some(end) => {
                let out = &self.data[self.pos..end];
                self.pos = end;
                Ok(out)
            }
            None => err("pickle ended early"),
        }
    }

    fn u8(&mut self) -> Result<u8, PickleError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u64, PickleError> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]) as u64)
    }

    fn u32(&mut self) -> Result<u64, PickleError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as u64)
    }

    fn u64(&mut self) -> Result<u64, PickleError> {
        let b = self.take(8)?;
        Ok(u64::from_le_bytes(b.try_into().unwrap()))
    }

    fn line(&mut self) -> Result<&'a [u8], PickleError> {
        let rest = &self.data[self.pos..];
        match rest.iter().position(|b| *b == b'\n') {
            Some(i) => {
                self.pos += i + 1;
                Ok(&rest[..i])
            }
            None => err("pickle ended early"),
        }
    }

    fn len_bounded(&self, n: u64) -> Result<usize, PickleError> {
        if n > (self.data.len() - self.pos) as u64 {
            return err("pickle length runs past the end of the data");
        }
        Ok(n as usize)
    }

    fn spend(&mut self, cost: u64) -> Result<(), PickleError> {
        self.budget = self.budget.checked_sub(cost).ok_or_else(|| PickleError("pickle is too large".into()))?;
        Ok(())
    }

    fn push(&mut self, v: Value) -> Result<(), PickleError> {
        self.spend(v.cost())?;
        self.stack.push(v);
        Ok(())
    }

    /// Push the result of `construct`, which may have copied a whole container.
    fn push_built(&mut self, v: Value) -> Result<(), PickleError> {
        self.spend(v.cost_of_copy())?;
        self.stack.push(v);
        Ok(())
    }

    fn pop(&mut self) -> Result<Value, PickleError> {
        self.stack.pop().ok_or_else(|| PickleError("pickle stack underflow".into()))
    }

    fn top(&self) -> Result<&Value, PickleError> {
        self.stack.last().ok_or_else(|| PickleError("pickle stack underflow".into()))
    }

    fn pop_mark(&mut self) -> Result<Vec<Value>, PickleError> {
        let mark = self.marks.pop().ok_or_else(|| PickleError("pickle mark missing".into()))?;
        if mark > self.stack.len() {
            return err("pickle mark past the stack");
        }
        Ok(self.stack.split_off(mark))
    }

    fn memo_get(&mut self, key: u64) -> Result<(), PickleError> {
        let v = self.memo.get(&key).cloned().ok_or_else(|| PickleError(format!("pickle memo {key} missing")))?;
        self.push(v)
    }

    fn memo_put(&mut self, key: u64) -> Result<(), PickleError> {
        self.spend(self.top()?.cost())?;
        let v = self.top()?.clone();
        self.memo.insert(key, v);
        Ok(())
    }

    fn str_value(&mut self, bytes: &[u8]) -> Result<(), PickleError> {
        self.push(Value::Str(String::from_utf8_lossy(bytes).into_owned()))
    }

    fn run(mut self) -> Result<Value, PickleError> {
        loop {
            let op = self.u8()?;
            match op {
                b'\x80' => {
                    self.u8()?; // PROTO
                }
                b'\x95' => {
                    self.u64()?; // FRAME: framing is a hint only
                }
                b'.' => return self.pop(), // STOP
                b'(' => self.marks.push(self.stack.len()), // MARK
                b'0' => {
                    self.pop()?; // POP
                }
                b'1' => {
                    self.pop_mark()?; // POP_MARK
                }
                b'2' => {
                    let v = self.top()?.clone(); // DUP
                    self.push(v)?;
                }
                b'N' => self.push(Value::None)?,
                b'\x88' => self.push(Value::Bool(true))?,
                b'\x89' => self.push(Value::Bool(false))?,
                b'I' => {
                    let line = self.line()?;
                    let text = String::from_utf8_lossy(line);
                    let v = match text.trim() {
                        "01" => Value::Bool(true),
                        "00" => Value::Bool(false),
                        t => Value::Int(t.parse().map_err(|_| PickleError(format!("bad INT {t}")))?),
                    };
                    self.push(v)?;
                }
                b'J' => {
                    let b = self.take(4)?;
                    self.push(Value::Int(i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as i64))?;
                }
                b'K' => {
                    let v = self.u8()? as i64;
                    self.push(Value::Int(v))?;
                }
                b'M' => {
                    let v = self.u16()? as i64;
                    self.push(Value::Int(v))?;
                }
                b'L' => {
                    let line = self.line()?;
                    let text = String::from_utf8_lossy(line);
                    let t = text.trim().trim_end_matches('L');
                    self.push(t.parse().map(Value::Int).unwrap_or_else(|_| Value::BigInt(t.as_bytes().to_vec())))?;
                }
                b'\x8a' | b'\x8b' => {
                    let n = if op == b'\x8a' { self.u8()? as u64 } else { self.u32()? };
                    let n = self.len_bounded(n)?;
                    let bytes = self.take(n)?.to_vec();
                    let v = if n == 0 {
                        Value::Int(0)
                    } else if n <= 8 {
                        let negative = bytes[n - 1] & 0x80 != 0;
                        let mut buf = [if negative { 0xff } else { 0 }; 8];
                        buf[..n].copy_from_slice(&bytes);
                        Value::Int(i64::from_le_bytes(buf))
                    } else {
                        Value::BigInt(bytes)
                    };
                    self.push(v)?;
                }
                b'F' => {
                    let line = self.line()?;
                    let v = String::from_utf8_lossy(line).trim().parse().unwrap_or(0.0);
                    self.push(Value::Float(v))?;
                }
                b'G' => {
                    let b = self.take(8)?;
                    self.push(Value::Float(f64::from_be_bytes(b.try_into().unwrap())))?;
                }
                b'S' => {
                    // STRING: a Python 2 repr, quoted.
                    let line = self.line()?;
                    let text = String::from_utf8_lossy(line);
                    let t = text.trim();
                    let inner = t.get(1..t.len().saturating_sub(1)).unwrap_or("");
                    self.push(Value::Str(inner.to_string()))?;
                }
                b'V' => {
                    let line = self.line()?;
                    let text = unescape_raw_unicode(line);
                    self.push(Value::Str(text))?;
                }
                b'T' | b'X' => {
                    let n = self.u32()?;
                    let n = self.len_bounded(n)?;
                    let b = self.take(n)?;
                    self.str_value(b)?;
                }
                b'U' | b'\x8c' => {
                    let n = self.u8()? as usize;
                    let b = self.take(n)?;
                    self.str_value(b)?;
                }
                b'\x8d' => {
                    let n = self.u64()?;
                    let n = self.len_bounded(n)?;
                    let b = self.take(n)?;
                    self.str_value(b)?;
                }
                b'B' | b'C' | b'\x8e' | b'\x96' => {
                    let n = match op {
                        b'B' => self.u32()?,
                        b'C' => self.u8()? as u64,
                        _ => self.u64()?,
                    };
                    let n = self.len_bounded(n)?;
                    let b = self.take(n)?.to_vec();
                    self.push(Value::Bytes(b))?;
                }
                b']' => self.push(Value::List(Rc::default()))?,
                b'l' => {
                    let items = self.pop_mark()?;
                    self.push(Value::List(Rc::new(RefCell::new(Items(items)))))?;
                }
                b'a' => {
                    let v = self.pop()?;
                    append(self.top()?, vec![v]);
                }
                b'e' => {
                    let items = self.pop_mark()?;
                    append(self.top()?, items);
                }
                b')' => self.push(Value::Tuple(Rc::default()))?,
                b't' => {
                    let items = self.pop_mark()?;
                    self.push(Value::Tuple(Rc::new(Items(items))))?;
                }
                b'\x85' | b'\x86' | b'\x87' => {
                    let n = (op - b'\x84') as usize;
                    if self.stack.len() < n {
                        return err("pickle stack underflow");
                    }
                    let items = self.stack.split_off(self.stack.len() - n);
                    self.push(Value::Tuple(Rc::new(Items(items))))?;
                }
                b'}' => self.push(Value::Dict(Rc::default()))?,
                b'd' => {
                    let items = self.pop_mark()?;
                    let pairs = pairs(items);
                    self.push(Value::Dict(Rc::new(RefCell::new(Entries(pairs)))))?;
                }
                b's' => {
                    let v = self.pop()?;
                    let k = self.pop()?;
                    set_items(self.top()?, vec![(k, v)]);
                }
                b'u' => {
                    let items = self.pop_mark()?;
                    let p = pairs(items);
                    set_items(self.top()?, p);
                }
                b'\x8f' => self.push(Value::Set(Rc::default()))?,
                b'\x90' => {
                    let items = self.pop_mark()?;
                    append(self.top()?, items);
                }
                b'\x91' => {
                    let items = self.pop_mark()?;
                    self.push(Value::Set(Rc::new(RefCell::new(Items(items)))))?;
                }
                b'c' => {
                    let module = String::from_utf8_lossy(self.line()?).into_owned();
                    let name = String::from_utf8_lossy(self.line()?).into_owned();
                    self.push(Value::Global(Rc::new((module, name))))?;
                }
                b'\x93' => {
                    let name = self.pop()?.as_str().unwrap_or_default().to_string();
                    let module = self.pop()?.as_str().unwrap_or_default().to_string();
                    self.push(Value::Global(Rc::new((module, name))))?;
                }
                b'R' => {
                    let args = self.pop()?;
                    let callable = self.pop()?;
                    let v = construct(callable, args.items());
                    self.push_built(v)?;
                }
                b'\x81' => {
                    let args = self.pop()?;
                    let cls = self.pop()?;
                    let v = construct(cls, args.items());
                    self.push_built(v)?;
                }
                b'\x92' => {
                    let _kwargs = self.pop()?;
                    let args = self.pop()?;
                    let cls = self.pop()?;
                    let v = construct(cls, args.items());
                    self.push_built(v)?;
                }
                b'o' => {
                    let mut items = self.pop_mark()?;
                    if items.is_empty() {
                        return err("OBJ without a class");
                    }
                    let cls = items.remove(0);
                    let v = construct(cls, items);
                    self.push_built(v)?;
                }
                b'i' => {
                    let module = String::from_utf8_lossy(self.line()?).into_owned();
                    let name = String::from_utf8_lossy(self.line()?).into_owned();
                    let items = self.pop_mark()?;
                    let v = construct(Value::Global(Rc::new((module, name))), items);
                    self.push_built(v)?;
                }
                b'b' => {
                    let state = self.pop()?;
                    build(self.top()?, state);
                }
                b'p' => {
                    let line = self.line()?;
                    let key = String::from_utf8_lossy(line).trim().parse().unwrap_or(0);
                    self.memo_put(key)?;
                }
                b'q' => {
                    let key = self.u8()? as u64;
                    self.memo_put(key)?;
                }
                b'r' => {
                    let key = self.u32()?;
                    self.memo_put(key)?;
                }
                b'\x94' => {
                    let key = self.memo.len() as u64;
                    self.memo_put(key)?;
                }
                b'g' => {
                    let line = self.line()?;
                    let key = String::from_utf8_lossy(line).trim().parse().unwrap_or(0);
                    self.memo_get(key)?;
                }
                b'h' => {
                    let key = self.u8()? as u64;
                    self.memo_get(key)?;
                }
                b'j' => {
                    let key = self.u32()?;
                    self.memo_get(key)?;
                }
                other => return err(format!("unsupported pickle opcode 0x{other:02x}")),
            }
        }
    }
}

fn pairs(items: Vec<Value>) -> Vec<(Value, Value)> {
    let mut out = Vec::with_capacity(items.len() / 2);
    let mut it = items.into_iter();
    while let (Some(k), Some(v)) = (it.next(), it.next()) {
        out.push((k, v));
    }
    out
}

fn append(target: &Value, items: Vec<Value>) {
    match target {
        Value::List(l) | Value::Set(l) => l.borrow_mut().extend(items),
        Value::Object(o) => o.borrow_mut().items.extend(items),
        _ => {}
    }
}

fn set_items(target: &Value, items: Vec<(Value, Value)>) {
    match target {
        Value::Dict(d) => d.borrow_mut().extend(items),
        Value::Object(o) => o.borrow_mut().entries.extend(items),
        _ => {}
    }
}

/// `BUILD`: a plain state dict on a dict-like target is merged in; anything else is kept as
/// the object's state.
fn build(target: &Value, state: Value) {
    if let Value::Object(o) = target {
        o.borrow_mut().state = Items(vec![state]);
    }
}

/// Calling a class or function. Builtin containers become real values; anything else is
/// recorded as an object of that class. Nothing is executed.
fn construct(callable: Value, args: Vec<Value>) -> Value {
    let Value::Global(g) = &callable else {
        return Value::Object(Rc::new(RefCell::new(Object { args: Items(args), ..Default::default() })));
    };
    let (module, name) = (g.0.as_str(), g.1.as_str());
    let builtin = matches!(module, "builtins" | "__builtin__" | "copy_reg" | "copyreg" | "_codecs");
    match (builtin, name) {
        (true, "set") | (true, "frozenset") => {
            Value::Set(Rc::new(RefCell::new(Items(args.first().map(|a| a.items()).unwrap_or_default()))))
        }
        (true, "list") => Value::List(Rc::new(RefCell::new(Items(args.first().map(|a| a.items()).unwrap_or_default())))),
        (true, "tuple") => Value::Tuple(Rc::new(Items(args.first().map(|a| a.items()).unwrap_or_default()))),
        (true, "dict") => Value::Dict(Rc::new(RefCell::new(Entries(args.first().map(|a| a.entries()).unwrap_or_default())))),
        // Python 2 pickles of `bytes` under Python 3: `_codecs.encode(text, "latin1")`.
        (true, "encode") => match args.first() {
            Some(Value::Str(s)) => Value::Bytes(s.chars().map(|c| c as u32 as u8).collect()),
            _ => Value::Bytes(Vec::new()),
        },
        // `copy_reg._reconstructor(cls, base, state)`: build an instance of `cls`.
        (true, "_reconstructor") => match args.first() {
            Some(Value::Global(cls)) => Value::Object(Rc::new(RefCell::new(Object {
                module: cls.0.clone(),
                class: cls.1.clone(),
                args: Items(args.get(2).cloned().filter(|a| !a.is_none()).into_iter().collect()),
                ..Default::default()
            }))),
            _ => Value::None,
        },
        _ => Value::Object(Rc::new(RefCell::new(Object {
            module: module.to_string(),
            class: name.to_string(),
            args: Items(args),
            ..Default::default()
        }))),
    }
}

/// Protocol 0 `UNICODE` uses raw-unicode-escape: only `\uXXXX` and `\UXXXXXXXX` are escapes.
fn unescape_raw_unicode(bytes: &[u8]) -> String {
    let text: String = bytes.iter().map(|b| *b as char).collect();
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() && (chars[i + 1] == 'u' || chars[i + 1] == 'U') {
            let n = if chars[i + 1] == 'u' { 4 } else { 8 };
            let hex: String = chars.iter().skip(i + 2).take(n).collect();
            if let Some(c) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                out.push(c);
                i += 2 + n;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // Bytes produced by CPython: pickle.dumps(value, protocol=N).
    #[test]
    fn reads_containers_and_scalars_at_protocol_2() {
        // {'a': [1, 2.5, None, True], 'b': ('x', b'y'), 'c': 2**70}
        let data: &[u8] = b"\x80\x02}q\x00(X\x01\x00\x00\x00aq\x01]q\x02(K\x01G@\x04\x00\x00\x00\x00\x00\x00N\x88eX\x01\x00\x00\x00bq\x03X\x01\x00\x00\x00xq\x04c_codecs\nencode\nq\x05X\x01\x00\x00\x00yq\x06X\x06\x00\x00\x00latin1q\x07\x86q\x08Rq\t\x86q\nX\x01\x00\x00\x00cq\x0b\x8a\t\x00\x00\x00\x00\x00\x00\x00\x00@u.";
        let v = loads(data).unwrap();
        let a = v.get("a").unwrap().items();
        assert_eq!(a[0].as_int(), Some(1));
        assert!(matches!(a[1], Value::Float(f) if (f - 2.5).abs() < 1e-9));
        assert!(a[2].is_none());
        assert!(matches!(a[3], Value::Bool(true)));
        let b = v.get("b").unwrap().items();
        assert_eq!(b[0].as_str(), Some("x"));
        assert!(matches!(&b[1], Value::Bytes(y) if y == b"y"));
        assert!(matches!(v.get("c"), Some(Value::BigInt(_))));
    }

    #[test]
    fn reads_shared_references_and_protocol_4_framing() {
        // l = [1]; pickle.dumps({'x': l, 'y': l, 's': {3}}, protocol=4)
        let data: &[u8] = b"\x80\x04\x95\x1e\x00\x00\x00\x00\x00\x00\x00}\x94(\x8c\x01x\x94]\x94K\x01a\x8c\x01y\x94h\x02\x8c\x01s\x94\x8f\x94(K\x03\x90u.";
        let v = loads(data).unwrap();
        let (Some(Value::List(x)), Some(Value::List(y))) = (v.get("x"), v.get("y")) else { panic!("lists") };
        assert!(Rc::ptr_eq(&x, &y));
        assert_eq!(v.get("s").unwrap().items()[0].as_int(), Some(3));
    }

    #[test]
    fn records_classes_without_running_them() {
        // An instance of a class with slots, as Ren'Py's AST nodes are pickled:
        // NEWOBJ(renpy.ast.Jump, ()) then BUILD((None, {'target': 'end'}))
        let data: &[u8] = b"\x80\x02crenpy.ast\nJump\nq\x00)\x81q\x01N}q\x02X\x06\x00\x00\x00targetq\x03X\x03\x00\x00\x00endq\x04s\x86q\x05b.";
        let v = loads(data).unwrap();
        assert_eq!(v.class_name().as_deref(), Some("Jump"));
        assert_eq!(v.attr("target").and_then(|t| t.text()).as_deref(), Some("end"));
    }

    /// A game writes these files, so one must not be able to crash VNCove: neither while the
    /// values are read and used, nor when they are let go of.
    #[test]
    fn very_deep_nesting_does_not_overflow_the_stack() {
        const DEEP: usize = 1_000_000;
        let nested = |start: &[u8], each: &[u8], end: &[u8]| {
            let mut data = start.to_vec();
            data.extend(each.repeat(DEEP));
            data.extend(end);
            data
        };
        let lists = [vec![b']'; DEEP], vec![b'a'; DEEP - 1], b".".to_vec()].concat();
        let tuples = nested(b")", b"\x85", b".");
        // Every object is the only argument of the next one.
        let class = b"cx\nY\nq\x00";
        let arguments = nested(&[&class[..], &b"h\x00".repeat(DEEP), b")"].concat(), b"\x81\x85", b".");
        // Every object is the state of the next one.
        let object = b"h\x00)\x81";
        let states = [&class[..], &object.repeat(DEEP / 2), &vec![b'b'; DEEP / 2 - 1], b"."].concat();
        let dicts = [b"N}".repeat(DEEP / 2), vec![b's'; DEEP / 2 - 1], b".".to_vec()].concat();
        for data in [lists, tuples, arguments, states, dicts] {
            let Ok(value) = loads(&data) else { continue };
            let _ = (value.text(), value.items(), value.entries(), value.attr("x"));
        }
    }

    #[test]
    fn a_small_file_cannot_ask_for_huge_copies() {
        // One long text, used again and again: two bytes for another megabyte.
        let text = vec![b'x'; 1 << 20];
        let head = [b"X".as_slice(), &(text.len() as u32).to_le_bytes(), &text, b"q\x00"].concat();
        let repeated = [&head[..], &b"h\x00".repeat(2_000), b"."].concat();
        assert!(loads(&repeated).is_err());
        // The same with a long list that is copied by `list(x)`.
        let mut copies = b"c__builtin__\nlist\nq\x01](".to_vec();
        copies.extend(b"N".repeat(20_000));
        copies.extend(b"e\x85q\x02");
        copies.extend(b"h\x01h\x02R".repeat(2_000));
        copies.push(b'.');
        assert!(loads(&copies).is_err());
    }

    #[test]
    fn fails_cleanly_on_truncated_or_unknown_data() {
        assert!(loads(b"\x80\x02}q\x00(X\x05\x00\x00\x00ab").is_err());
        assert!(loads(b"\x80\x02\xff.").is_err());
        assert!(loads(b"").is_err());
        // A declared length far past the end must not allocate or panic.
        assert!(loads(b"\x80\x04\x8d\xff\xff\xff\xff\xff\xff\xff\x7f").is_err());
    }
}
