//! Heap snapshots: what is on the heap and what holds it, in the format of V8's `.heapsnapshot`
//! files, which Chrome's developer tools read.
//!
//! A host function asks for one, and the collection that runs when it returns walks the heap from the
//! same roots as marking, which has just said what of the weakly held is alive. The names of
//! properties and functions are looked up when the text is made, as they are the program's.

use super::collections::Holds;
use super::record::Kind;
use super::{
    ARRAY_PROTO, ArrayRec, Block, COLLECTION, CUSTOM_PROTO, ClosureRec, FUNCTION_PROTO, GLOBAL_OBJECT, HashMap, Heap, NO_ARRAY, NO_MADE_FUNC, NO_OBJECT, NO_PARENT, NO_PROTO,
    ObjectRec, SPARSE,
};
use crate::RunError;
use crate::value::{Big, Pool, S, V, Val, units};
use std::io::Write;

/// The units of a string that its name in the snapshot keeps, as in V8.
const NAME_UNITS: usize = 1024;

/// A snapshot on its way.
pub(crate) enum Dump {
    /// The next collection makes it. `numbers`: numbers are nodes too. `constructor`: the property's
    /// name, if the program has it.
    Asked { numbers: bool, constructor: Option<u32> },
    Made(Graph),
}

/// What a node is, by its place in `node_types` of [META].
#[derive(Clone, Copy)]
enum Node {
    Hidden = 0,
    Array = 1,
    String = 2,
    Object = 3,
    Closure = 5,
    Number = 7,
    Synthetic = 9,
    Slice = 11,
    Symbol = 12,
    BigInt = 13,
}

/// How one holds another, by its place in `edge_types` of [META].
#[derive(Clone, Copy)]
enum Edge {
    Context = 0,
    Element = 1,
    Property = 2,
    Internal = 3,
    Hidden = 4,
    Shortcut = 5,
    Weak = 6,
}

enum Name {
    Is(&'static str),
    Text(Box<str>),
    /// A string of the program's.
    Const(u32),
    /// A property's.
    Atom(u32),
    /// A function's.
    Function(u32),
    /// The place of an element, or of something without a name.
    Index(u32),
}

struct NodeRec {
    kind: Node,
    name: Name,
    id: u64,
    size: usize,
    edges: u32,
}

struct EdgeRec {
    kind: Edge,
    name: Name,
    to: u32,
}

pub(crate) struct Graph {
    nodes: Vec<NodeRec>,
    /// Those from the first node, then from the second, and so on.
    edges: Vec<EdgeRec>,
}

/// Which thing a value refers to: values that differ may be parts of one string.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Thing {
    Root(u32),
    Object(u32),
    Array(u32),
    Closure(u32),
    Cell(u32),
    Block(u32),
    Symbol(u32),
    BigInt(u32),
    /// One without captures, by its number in the program.
    Function(u32),
    /// By its bits, as are the rest of those without a place on the heap.
    Number(u64),
    NumberText(u64),
    Value(u64),
}

/// The synthetic nodes, which come first.
const ROOT: u32 = 0;
const GC_ROOTS: u32 = 1;
const STACK_ROOTS: u32 = 2;
const STRONG_ROOTS: u32 = 3;

struct Walk<'a> {
    heap: &'a Heap,
    numbers: bool,
    constructor: Option<u32>,
    places: HashMap<Thing, u32>,
    /// By node: the thing, to look into it once its turn comes.
    things: Vec<Thing>,
    graph: Graph,
}

/// `--heapsnapshot-near-heap-limit`: how many more snapshots a full heap makes before that ends the
/// program, and what takes their text.
pub(crate) struct NearLimit {
    pub left: u32,
    pub write: fn(Vec<u8>),
}

/// What a snapshot at the limit adds to it. V8 adds the most its young generation may have.
const HEADROOM: usize = 48 << 20;

impl Heap {
    /// Has the next collection make a snapshot.
    pub(crate) fn ask_dump(&mut self, pool: Pool<'_>, numbers: bool) {
        let name: Vec<u16> = "constructor".encode_utf16().collect();
        let constructor = self.lookup_atom(pool, &name);
        self.dump = Some(Box::new(Dump::Asked { numbers, constructor }));
        self.request_collection();
    }

    pub(crate) fn dump_near_limit(&mut self, left: u32, write: fn(Vec<u8>)) {
        self.near_limit = Some(NearLimit { left, write });
    }

    /// The heap is full, by a collection from `roots`: makes one of the snapshots that are left, if
    /// any is, and lets the program go on. Without `pool` the next safe point does.
    pub(crate) fn dump_at_limit(&mut self, pool: Option<Pool<'_>>, roots: &[Val], limit: usize) -> Result<(), RunError> {
        let Some(near) = self.near_limit.as_mut().filter(|near| near.left > 0) else { return Err(RunError::HeapLimit) };
        let Some(pool) = pool else {
            self.request_collection();
            return Ok(());
        };
        near.left -= 1;
        let write = near.write;
        self.headroom += HEADROOM;
        self.ask_dump(pool, true);
        let result = self.collect(roots, limit);
        write(self.take_dump(pool).unwrap_or_default());
        result
    }

    /// Makes the snapshot that was asked for, when the heap is marked: `roots` are all roots, of which
    /// the first `stack` are the stack's.
    #[cold]
    pub(super) fn make_dump(&mut self, roots: &[Val], stack: usize) {
        if let Some(&Dump::Asked { numbers, constructor }) = self.dump.as_deref() {
            let graph = Walk::new(self, numbers, constructor).all(roots, stack);
            self.dump = Some(Box::new(Dump::Made(graph)));
        }
    }

    /// The text of the snapshot, once.
    pub(crate) fn take_dump(&mut self, pool: Pool<'_>) -> Option<Vec<u8>> {
        match *self.dump.take()? {
            Dump::Made(graph) => Some(Writer { heap: self, pool, strings: Vec::new(), numbers: HashMap::default(), known: HashMap::default() }.write(&graph)),
            Dump::Asked { .. } => None,
        }
    }
}

impl<'a> Walk<'a> {
    fn new(heap: &'a Heap, numbers: bool, constructor: Option<u32>) -> Self {
        let graph = Graph { nodes: Vec::new(), edges: Vec::new() };
        Self { heap, numbers, constructor, places: HashMap::default(), things: Vec::new(), graph }
    }

    fn all(mut self, roots: &[Val], stack: usize) -> Graph {
        for (place, name) in ["", "(GC roots)", "(Stack roots)", "(Strong roots)"].into_iter().enumerate() {
            self.add(Thing::Root(place as u32), Node::Synthetic, Name::Is(name), 0);
        }
        let mut next = 0;
        while let Some(&thing) = self.things.get(next) {
            let before = self.graph.edges.len();
            match thing {
                Thing::Root(ROOT) => {
                    self.edge(Edge::Element, Name::Index(1), GC_ROOTS);
                    self.hold(Edge::Shortcut, Name::Is("global"), self.heap.intrinsics[GLOBAL_OBJECT]);
                }
                Thing::Root(GC_ROOTS) => {
                    self.edge(Edge::Element, Name::Index(0), STACK_ROOTS);
                    self.edge(Edge::Element, Name::Index(1), STRONG_ROOTS);
                }
                Thing::Root(STACK_ROOTS) => self.roots(&roots[..stack]),
                Thing::Root(_) => self.roots(&roots[stack..]),
                _ => self.look_into(thing),
            }
            self.graph.nodes[next].edges = (self.graph.edges.len() - before) as u32;
            next += 1;
        }
        self.graph
    }

    fn add(&mut self, thing: Thing, kind: Node, name: Name, size: usize) -> u32 {
        let place = self.things.len() as u32;
        // Odd, as V8's own objects have. A thing with a place on the heap keeps its number for as long
        // as it is there; the others are numbered in turn.
        let (tag, number) = match thing {
            Thing::Root(number) => (0, number),
            Thing::Object(number) => (1, number),
            Thing::Array(number) => (2, number),
            Thing::Closure(number) => (3, number),
            Thing::Cell(number) => (4, number),
            Thing::Block(number) => (5, number),
            Thing::Symbol(number) => (6, number),
            Thing::BigInt(number) => (7, number),
            Thing::Function(number) => (8, number),
            Thing::Number(_) | Thing::NumberText(_) | Thing::Value(_) => (9, place),
        };
        self.graph.nodes.push(NodeRec { kind, name, id: (u64::from(number) << 4 | tag) << 1 | 1, size, edges: 0 });
        self.things.push(thing);
        self.places.insert(thing, place);
        place
    }

    fn edge(&mut self, kind: Edge, name: Name, to: u32) {
        self.graph.edges.push(EdgeRec { kind, name, to });
    }

    /// An edge to `value`, if that is something the snapshot has.
    fn hold(&mut self, kind: Edge, name: Name, value: Val) {
        if let Some(to) = self.node_of(value) {
            self.edge(kind, name, to);
        }
    }

    fn roots(&mut self, values: &[Val]) {
        for (at, &value) in values.iter().enumerate().filter(|(_, value)| value.on_heap()) {
            self.hold(Edge::Element, Name::Index(at as u32), value);
        }
    }

    /// Those without names, by their places.
    fn list(&mut self, kind: Edge, values: &[Val]) {
        for (at, &value) in values.iter().enumerate() {
            self.hold(kind, Name::Index(at as u32), value);
        }
    }

    /// The node of `value`, made now if it has none.
    fn node_of(&mut self, value: Val) -> Option<u32> {
        let thing = match value.unpack() {
            V::Uninit => return None,
            _ if value == Val::HOLE => return None,
            V::Num(_) if !self.numbers => return None,
            V::Object(index) => Thing::Object(index),
            V::Array(index) => Thing::Array(index),
            V::Closure(index) => Thing::Closure(index),
            V::Cell(index) => Thing::Cell(index),
            V::Symbol(index) => Thing::Symbol(index),
            V::Str(S::Heap { block, .. }) => Thing::Block(block),
            V::BigInt(Big::Heap(index)) => Thing::BigInt(index),
            V::Fn(func) => Thing::Function(func),
            V::Num(number) => Thing::Number(number.to_bits()),
            V::Str(_) | V::BigInt(_) | V::Undefined | V::Null | V::Bool(_) => Thing::Value(value.raw_bits()),
        };
        if let Some(&place) = self.places.get(&thing) {
            return Some(place);
        }
        let heap = self.heap;
        let (kind, name, size) = match value.unpack() {
            V::Object(index) => {
                let rec = heap.objects.get(index)?;
                let kind = if rec.is_class() { Node::Closure } else { Node::Object };
                (kind, self.name_of(index, rec), size_of::<ObjectRec>() + rec.capacity as usize * size_of::<Val>() + self.carried(rec))
            }
            V::Array(index) => {
                let rec = heap.arrays.get(index)?;
                let size = size_of::<ArrayRec>() + rec.capacity as usize * size_of::<Val>();
                if rec.flags & COLLECTION != 0 {
                    (Node::Array, Name::Is("(collection entries)"), size)
                } else {
                    let props = (rec.flags & CUSTOM_PROTO != 0).then(|| heap.objects.get(rec.props)).flatten();
                    (Node::Object, props.and_then(|props| self.made_by(props)).unwrap_or(Name::Is("Array")), size)
                }
            }
            V::Closure(index) => {
                let rec = heap.closures.get(index)?;
                (Node::Closure, Name::Function(rec.func), size_of::<ClosureRec>() + rec.caps_capacity as usize * size_of::<u32>())
            }
            V::Fn(func) => (Node::Closure, Name::Function(func), 0),
            V::Cell(index) => {
                heap.cells.get(index)?;
                (Node::Hidden, Name::Is("(captured variable)"), size_of::<Val>())
            }
            V::Symbol(_) => (Node::Symbol, Name::Is("symbol"), size_of::<(Val, u32)>()),
            V::BigInt(Big::Heap(index)) => (Node::BigInt, Name::Is("bigint"), heap.bigints.size(index)),
            V::BigInt(_) => (Node::BigInt, Name::Is("bigint"), 0),
            V::Str(S::Const(id)) => (Node::String, Name::Const(id), 0),
            V::Str(S::Short(text)) => (Node::String, text_name(&crate::value::Units::Short(text).lossy()), 0),
            V::Str(S::Heap { block, .. }) => {
                let rec = heap.blocks.get(block)?;
                let shown = rec.used.min(NAME_UNITS as u32);
                let text = text_name(&heap.str_units(block, shown).lossy());
                let own = if rec.parent != NO_PARENT { 0 } else { rec.capacity() as usize * if rec.wide() { 2 } else { 1 } };
                (if rec.parent != NO_PARENT { Node::Slice } else { Node::String }, text, size_of::<Block>() + own)
            }
            V::Num(number) => (Node::Number, Name::Is(if number.fract() == 0.0 && number.abs() < 2_147_483_648.0 { "smi number" } else { "heap number" }), 0),
            V::Undefined => (Node::Hidden, Name::Is("undefined"), 0),
            V::Null => (Node::Hidden, Name::Is("null"), 0),
            V::Bool(value) => (Node::Hidden, Name::Is(if value { "true" } else { "false" }), 0),
            V::Uninit => return None,
        };
        Some(self.add(thing, kind, name, size))
    }

    /// What V8 calls object `index`: a class by its name, others by their constructor's.
    fn name_of(&self, index: u32, rec: &ObjectRec) -> Name {
        if rec.is_class() {
            return self.function_name(self.heap.links.constructor(rec)).unwrap_or(Name::Is(""));
        }
        if self.heap.is_global_object(Val::object(index)) {
            return Name::Is("global");
        }
        if rec.is_generator() {
            return Name::Is("Generator");
        }
        if rec.made_func != NO_MADE_FUNC {
            return Name::Function(rec.made_func);
        }
        if rec.is_proxy() {
            return Name::Is("Proxy");
        }
        self.made_by(rec).unwrap_or(Name::Is("Object"))
    }

    /// The name of `constructor` that `rec` inherits. No code of the program's runs.
    fn made_by(&self, rec: &ObjectRec) -> Option<Name> {
        let constructor = self.constructor?;
        let mut proto = self.heap.shapes.proto(rec.shape);
        while proto != NO_PROTO {
            let rec = self.heap.objects.get(proto)?;
            if let Some((slot, _)) = self.heap.shapes.peek(rec.shape, constructor) {
                let value = *self.heap.slots.data.get((rec.start + slot) as usize)?;
                return self.function_name(self.heap.constructor(value).unwrap_or(value));
            }
            proto = self.heap.shapes.proto(rec.shape);
        }
        None
    }

    fn function_name(&self, function: Val) -> Option<Name> {
        match function.unpack() {
            V::Closure(index) => self.heap.closures.get(index).map(|rec| Name::Function(rec.func)),
            V::Fn(func) => Some(Name::Function(func)),
            _ => None,
        }
    }

    /// The bytes of an `ArrayBuffer`.
    fn carried(&self, rec: &ObjectRec) -> usize {
        self.heap.links.get(rec, Kind::Host).map_or(0, |host| self.heap.buffers.held_by(host))
    }

    fn look_into(&mut self, thing: Thing) {
        let heap = self.heap;
        match thing {
            Thing::Object(index) => {
                let Some(&rec) = heap.objects.get(index) else { return };
                self.properties(index, &rec);
                for (at, value) in heap.beside(&rec).into_iter().enumerate() {
                    self.hold(Edge::Hidden, Name::Index(at as u32), value);
                }
            }
            Thing::Array(index) => {
                let Some(&rec) = heap.arrays.get(index) else { return };
                self.held_properties(rec.props, ARRAY_PROTO);
                if rec.flags & SPARSE != 0 {
                    for (at, value) in heap.held_items(index) {
                        self.hold(Edge::Element, Name::Index(at), value);
                    }
                    return;
                }
                let elements = &heap.slots.data[rec.start as usize..(rec.start + rec.len) as usize];
                if rec.flags & COLLECTION == 0 || heap.holds(index) == Holds::Strong {
                    return self.list(Edge::Element, elements);
                }
                for (at, &value) in elements.iter().enumerate() {
                    if heap.is_marked(value) {
                        self.hold(Edge::Weak, Name::Index(at as u32), value);
                    }
                }
            }
            Thing::Closure(index) => {
                let Some(&rec) = heap.closures.get(index) else { return };
                self.held_properties(rec.props, FUNCTION_PROTO);
                if rec.bound != NO_ARRAY {
                    self.hold(Edge::Internal, Name::Is("bound"), Val::array(rec.bound));
                }
                for at in 0..rec.caps_len {
                    let cell = heap.captured.data[(rec.caps_start + at) as usize];
                    self.hold(Edge::Hidden, Name::Index(at), Val::cell(cell));
                }
                self.hold(Edge::Context, Name::Is("context"), rec.realm);
            }
            Thing::Cell(index) => {
                let Some(&value) = heap.cells.get(index) else { return };
                self.hold(Edge::Internal, Name::Is("value"), value);
            }
            Thing::Block(index) => {
                let Some(parent) = heap.blocks.get(index).map(|block| block.parent).filter(|&parent| parent != NO_PARENT && parent != index) else { return };
                self.hold(Edge::Internal, Name::Is("parent"), Val::heap_str(parent, super::LONG_STR));
            }
            Thing::Symbol(index) => {
                let Some(&(description, _)) = heap.symbols.get(index as usize) else { return };
                self.hold(Edge::Internal, Name::Is("name"), description);
            }
            Thing::Function(func) => {
                self.held_properties(heap.fn_objects.get(func as usize).copied().unwrap_or(NO_OBJECT), FUNCTION_PROTO);
            }
            Thing::Number(bits) => {
                let text = text_name(&crate::number_text(f64::from_bits(bits)));
                let to = self.add(Thing::NumberText(bits), Node::String, text, 0);
                self.edge(Edge::Internal, Name::Is("value"), to);
            }
            Thing::BigInt(_) | Thing::NumberText(_) | Thing::Value(_) | Thing::Root(_) => {}
        }
    }

    /// The properties of an array or a function, which an object holds for it once it has any. Without
    /// one its prototype is the intrinsic `proto`.
    fn held_properties(&mut self, object: u32, proto: usize) {
        if object == NO_OBJECT {
            self.hold(Edge::Property, Name::Is("__proto__"), self.heap.intrinsics[proto]);
        } else if let Some(&rec) = self.heap.objects.get(object) {
            self.properties(object, &rec);
            // What a function carries for the host is with them.
            self.hold(Edge::Internal, Name::Is("properties"), Val::object(object));
        }
    }

    fn properties(&mut self, index: u32, rec: &ObjectRec) {
        for (atom, value) in self.heap.properties(index) {
            let kind = if self.heap.private_atoms.contains(&atom) { Edge::Internal } else { Edge::Property };
            self.hold(kind, Name::Atom(atom), value);
        }
        let proto = self.heap.shapes.proto(rec.shape);
        if proto != NO_PROTO {
            self.hold(Edge::Property, Name::Is("__proto__"), Val::object(proto));
        }
    }
}

fn text_name(text: &str) -> Name {
    Name::Text(text.into())
}

/// What the numbers of a snapshot mean: V8's, by which its readers find their way.
const META: &str = concat!(
    r#"{"node_fields":["type","name","id","self_size","edge_count","detachedness"],"#,
    r#""node_types":[["hidden","array","string","object","code","closure","regexp","number","native","synthetic","#,
    r#""concatenated string","sliced string","symbol","bigint","object shape"],"string","number","number","number","number"],"#,
    r#""edge_fields":["type","name_or_index","to_node"],"#,
    r#""edge_types":[["context","element","property","internal","hidden","shortcut","weak"],"string_or_number","node"],"#,
    r#""trace_function_info_fields":["function_id","name","script_name","script_id","line","column"],"#,
    r#""trace_node_fields":["id","function_info_index","count","size","children"],"#,
    r#""sample_fields":["timestamp_us","last_assigned_id"],"location_fields":["object_index","script_id","line","column"]}"#,
);
/// Numbers per node: `node_fields`.
const NODE_FIELDS: u32 = 6;

/// A name whose text is looked up once.
#[derive(PartialEq, Eq, Hash)]
enum Known {
    Const(u32),
    Atom(u32),
    Function(u32),
}

struct Writer<'a> {
    heap: &'a Heap,
    pool: Pool<'a>,
    strings: Vec<String>,
    /// The place of a text in `strings`.
    numbers: HashMap<String, u32>,
    known: HashMap<Known, u32>,
}

impl Writer<'_> {
    fn string(&mut self, text: String) -> u32 {
        if let Some(&number) = self.numbers.get(&text) {
            return number;
        }
        let number = self.strings.len() as u32;
        self.strings.push(text.clone());
        self.numbers.insert(text, number);
        number
    }

    fn name(&mut self, name: &Name) -> u32 {
        let known = match *name {
            Name::Index(index) => return index,
            Name::Is(text) => return self.string(text.to_owned()),
            Name::Text(ref text) => return self.string(text.to_string()),
            Name::Const(id) => Known::Const(id),
            Name::Atom(atom) => Known::Atom(atom),
            Name::Function(func) => Known::Function(func),
        };
        if let Some(&number) = self.known.get(&known) {
            return number;
        }
        let text = match known {
            Known::Const(id) => units(self.pool, self.heap, S::Const(id)).lossy().chars().take(NAME_UNITS).collect(),
            Known::Atom(atom) => {
                let text = String::from_utf16_lossy(self.heap.atoms.name(self.pool, atom));
                // A private name has its class after a NUL.
                let text = text.split('\0').next().unwrap_or_default();
                match text.strip_prefix("Symbol(").and_then(|text| text.strip_suffix(')')).filter(|_| self.heap.is_symbol_atom(atom)) {
                    // As the program writes it.
                    Some(private) if private.starts_with('#') => private.to_owned(),
                    Some(description) => format!("<symbol {description}>"),
                    None => text.to_owned(),
                }
            }
            Known::Function(func) => {
                let meta = self.heap.fn_meta(self.pool, func);
                meta.map_or_else(String::new, |meta| String::from_utf16_lossy(meta.name.units(self.pool.units)))
            }
        };
        let number = self.string(text);
        self.known.insert(known, number);
        number
    }

    fn write(mut self, graph: &Graph) -> Vec<u8> {
        let mut out = Vec::with_capacity(graph.nodes.len() * 24 + graph.edges.len() * 12);
        // The first is for no string.
        self.strings.push("<dummy>".to_owned());
        // Writing to a `Vec` does not fail.
        let _ = write!(
            out,
            "{{\"snapshot\":{{\"meta\":{META},\"node_count\":{},\"edge_count\":{},\"trace_function_count\":0,\"extra_native_bytes\":0}},\n\"nodes\":[",
            graph.nodes.len(),
            graph.edges.len()
        );
        for (at, node) in graph.nodes.iter().enumerate() {
            let name = self.name(&node.name);
            let comma = if at == 0 { "" } else { "\n," };
            let _ = write!(out, "{comma}{},{name},{},{},{},0", node.kind as u8, node.id, node.size, node.edges);
        }
        out.extend_from_slice(b"],\n\"edges\":[");
        for (at, edge) in graph.edges.iter().enumerate() {
            let name = self.name(&edge.name);
            let comma = if at == 0 { "" } else { "\n," };
            // Private names of the program are properties, unlike the slots of the library.
            let private = matches!(edge.name, Name::Atom(_)) && self.strings[name as usize].starts_with('#');
            let kind = if private { Edge::Property } else { edge.kind };
            let _ = write!(out, "{comma}{},{name},{}", kind as u8, edge.to * NODE_FIELDS);
        }
        out.extend_from_slice(b"],\n\"trace_function_infos\":[],\n\"trace_tree\":[],\n\"samples\":[],\n\"locations\":[],\n\"strings\":[");
        for (at, text) in self.strings.iter().enumerate() {
            out.extend_from_slice(if at == 0 { b"" } else { b",\n" });
            quote(&mut out, text);
        }
        out.extend_from_slice(b"]}");
        out
    }
}

/// `text` as a JSON string.
fn quote(out: &mut Vec<u8>, text: &str) {
    out.push(b'"');
    for c in text.chars() {
        let _ = match c {
            '"' | '\\' => write!(out, "\\{c}"),
            '\n' => write!(out, "\\n"),
            c if c < ' ' => write!(out, "\\u{:04x}", c as u32),
            c => write!(out, "{c}"),
        };
    }
    out.push(b'"');
}
