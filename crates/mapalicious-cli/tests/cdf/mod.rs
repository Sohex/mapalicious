//! Writes classic NetCDF files (CDF-1), for layouts the samples do not have.

#![allow(clippy::cast_possible_truncation, reason = "small files")]

/// An attribute's value.
#[derive(Clone)]
pub enum Att {
    Text(String),
    Double(Vec<f64>),
}

/// A variable's stored values.
#[derive(Clone)]
pub enum Data {
    Char(Vec<u8>),
    Short(Vec<i16>),
    Int(Vec<i32>),
    Double(Vec<f64>),
}

#[derive(Clone)]
pub struct Var {
    name: String,
    /// Places in the file's list of dimensions.
    dims: Vec<usize>,
    pub attributes: Vec<(&'static str, Att)>,
    data: Data,
}

impl Var {
    pub fn new(name: &str, dims: &[usize], data: Data) -> Self {
        Self {
            name: name.to_owned(),
            dims: dims.to_vec(),
            attributes: Vec::new(),
            data,
        }
    }

    pub fn with(mut self, attributes: Vec<(&'static str, Att)>) -> Self {
        self.attributes = attributes;
        self
    }
}

impl Data {
    /// The type's code, its count and the values, big-endian.
    fn encoded(&self) -> (u32, usize, Vec<u8>) {
        match self {
            Self::Char(v) => (2, v.len(), v.clone()),
            Self::Short(v) => (3, v.len(), v.iter().flat_map(|x| x.to_be_bytes()).collect()),
            Self::Int(v) => (4, v.len(), v.iter().flat_map(|x| x.to_be_bytes()).collect()),
            Self::Double(v) => (6, v.len(), v.iter().flat_map(|x| x.to_be_bytes()).collect()),
        }
    }
}

fn word(to: &mut Vec<u8>, value: usize) {
    to.extend_from_slice(&(value as u32).to_be_bytes());
}

fn padded(to: &mut Vec<u8>, bytes: &[u8]) {
    to.extend_from_slice(bytes);
    to.resize(to.len().next_multiple_of(4), 0);
}

fn name(to: &mut Vec<u8>, text: &str) {
    word(to, text.len());
    padded(to, text.as_bytes());
}

fn list(to: &mut Vec<u8>, tag: usize, count: usize) {
    word(to, if count == 0 { 0 } else { tag });
    word(to, count);
}

/// The header, with each variable's data at `begins`, and `records` of them.
fn header(dims: &[(&str, u32)], vars: &[Var], begins: &[usize], records: usize) -> Vec<u8> {
    let mut out = b"CDF\x01".to_vec();
    word(&mut out, records);
    list(&mut out, 0x0A, dims.len());
    for &(dimension, length) in dims {
        name(&mut out, dimension);
        word(&mut out, length as usize);
    }
    list(&mut out, 0x0C, 0);
    list(&mut out, 0x0B, vars.len());
    for (var, &begin) in vars.iter().zip(begins) {
        name(&mut out, &var.name);
        word(&mut out, var.dims.len());
        for &d in &var.dims {
            word(&mut out, d);
        }
        list(&mut out, 0x0C, var.attributes.len());
        for (attribute, value) in &var.attributes {
            name(&mut out, attribute);
            let (code, count, bytes) = match value {
                Att::Text(text) => (2, text.len(), text.clone().into_bytes()),
                Att::Double(v) => Data::Double(v.clone()).encoded(),
            };
            word(&mut out, code as usize);
            word(&mut out, count);
            padded(&mut out, &bytes);
        }
        let (code, _, bytes) = var.data.encoded();
        word(&mut out, code as usize);
        word(&mut out, bytes.len().next_multiple_of(4));
        word(&mut out, begin);
    }
    out
}

/// A file of these dimensions, 0 for the unlimited one, and variables. At most
/// one variable may run along the unlimited dimension, as its first.
pub fn cdf(dims: &[(&str, u32)], vars: &[Var]) -> Vec<u8> {
    let is_record = |var: &Var| var.dims.first().is_some_and(|&d| dims[d].1 == 0);
    let records = vars.iter().find(|v| is_record(v)).map_or(0, |var| {
        let each: u32 = var.dims[1..].iter().map(|&d| dims[d].1).product();
        var.data.encoded().1 / each as usize
    });
    let none = vec![0; vars.len()];
    let mut at = header(dims, vars, &none, records).len();
    let mut begins = none;
    // The records come after everything else.
    let mut order: Vec<usize> = (0..vars.len()).collect();
    order.sort_by_key(|&i| is_record(&vars[i]));
    for &i in &order {
        begins[i] = at;
        at += vars[i].data.encoded().2.len().next_multiple_of(4);
    }
    let mut out = header(dims, vars, &begins, records);
    for &i in &order {
        padded(&mut out, &vars[i].data.encoded().2);
    }
    out
}
