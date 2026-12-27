use super::*;

pub(in super::super) fn rust_carrier(shared: bool, bound: &str) -> String {
    if shared {
        format!("::std::sync::Arc<dyn {bound} + ::std::marker::Send + ::std::marker::Sync>")
    } else {
        format!("::std::rc::Rc<dyn {bound}>")
    }
}

/// Follow each assignment of the adapter in program order. Locals must be
/// fresh, including those inside callbacks which could shadow a result.
pub(in super::super) struct GoAdapter<'a> {
    lines: std::str::Lines<'a>,
    names: BTreeSet<&'a str>,
    pub alias: BTreeMap<&'a str, String>,
    pub method: &'a str,
    target: &'a str,
}
impl<'a> GoAdapter<'a> {
    pub(in super::super) fn new(body: &'a str, types: &[&'a str]) -> Result<Self> {
        let mut reader = Self {
            lines: body.trim().lines(),
            names: BTreeSet::new(),
            alias: BTreeMap::new(),
            method: "",
            target: "",
        };
        require(!types.is_empty(), "go type parameters")?;
        for (i, &t) in types.iter().enumerate() {
            let alias = format!("KioT{i}");
            reader.expect(&format!("type {alias} = {t}"))?;
            require(
                reader.alias.insert(t, alias).is_none(),
                "go type parameters",
            )?;
        }
        let mut callee = reader.declare("any")?;
        reader.method = reader.capture(&format!(r"{callee} = ns\.pkg\.(\w+)"))?;
        for _ in types {
            let value = reader.bind(
                "any",
                &format!("kioDeferredBodyValue(ns.pkg.host, {callee}).(func() any)()"),
            )?;
            callee = reader.bind("any", value)?;
        }
        reader.target = callee;
        Ok(reader)
    }
    pub(in super::super) fn expect(&mut self, line: &str) -> Result {
        let actual = self.lines.next().unwrap_or_default().trim();
        require(
            actual == line,
            format!("go adapter expected {line}, got {actual:?}"),
        )
    }
    fn capture(&mut self, pattern: &str) -> Result<&'a str> {
        let actual = self.lines.next().unwrap_or_default().trim();
        let [value] = one(actual, &format!("^{pattern}$"))
            .map_err(|_| format!("go adapter expected {pattern}, got {actual:?}"))?;
        Ok(value)
    }
    pub(in super::super) fn fresh(&mut self, pattern: &str) -> Result<&'a str> {
        let name = self.capture(pattern)?;
        require(self.names.insert(name), "go adapter repeated local")?;
        Ok(name)
    }
    pub(in super::super) fn declare(&mut self, ty: &str) -> Result<&'a str> {
        self.fresh(&format!(r"var (__kio_\w+) {}", escape(ty)))
    }
    pub(in super::super) fn bind(&mut self, ty: &str, expr: &str) -> Result<&'a str> {
        let name = self.declare(ty)?;
        self.expect(&format!("{name} = {expr}"))?;
        Ok(name)
    }
    pub(in super::super) fn pack(&mut self, value: &str) -> Result<&'a str> {
        self.bind("any", &format!("kioDeferredNative({value}, nil)"))
    }
    pub(in super::super) fn unpack(&mut self, ty: &str, value: &str) -> Result<&'a str> {
        self.bind(
            ty,
            &format!("kioDeferredNativeValue[{ty}](ns.pkg.host, {value})"),
        )
    }
    pub(in super::super) fn finish(&mut self, args: &[&str], ret: &str) -> Result {
        let signature = vec!["any"; args.len()].join(", ");
        let invoke = format!(
            "kioDeferredBodyValue(ns.pkg.host, {}).(func({signature}) any)",
            self.target
        );
        let result = self.bind("any", &format!("{invoke}({})", args.join(", ")))?;
        let ty = self.alias.get(ret).ok_or("go return type")?.clone();
        let answer = self.unpack(&ty, result)?;
        self.expect(&format!("return {answer}"))?;
        require(self.lines.next().is_none(), "go adapter after return")
    }
}

// Native parameters can be distinct even when they have the same erased
// representation. Reconstruct the tree without relying on local spellings.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in super::super) enum Witness {
    Type(String),
    Pair(String, Box<Witness>, Box<Witness>),
}
impl Witness {
    pub(in super::super) fn leaf(name: &str) -> Self {
        Self::Type(name.into())
    }
    pub(in super::super) fn pair(op: &str, a: Self, b: Self) -> Self {
        Self::Pair(op.into(), Box::new(a), Box::new(b))
    }
}

pub(in super::super) fn swift_witness(
    recipe: &str,
    leaves: &BTreeMap<String, Witness>,
    label: &str,
) -> Result<Witness> {
    let [block, result] = one(
        recipe,
        r"^\{ \(\) -> any __KioTypeWitness in (.*); return (\w+) \}\(\)$",
    )
    .map_err(|_| label.to_owned())?;
    let mut env = leaves.clone();
    let node = Regex::new(r"^__kio(Product|Function|Sum)Type\((\w+), (\w+)\)$")?;
    for statement in block.split("; ") {
        let [key, rhs] = one(statement, r"^let (\w+): any __KioTypeWitness = (.+)$")
            .map_err(|_| label.to_owned())?;
        let lookup = |key: &str| env.get(key).cloned().ok_or_else(|| label.to_owned());
        let value = if let Some(m) = node.captures(rhs)? {
            Witness::pair(&m[1], lookup(&m[2])?, lookup(&m[3])?)
        } else {
            lookup(rhs)?
        };
        require(env.insert(key.to_owned(), value).is_none(), label)?;
    }
    env.remove(result).ok_or_else(|| label.to_string().into())
}

pub(in super::super) fn swift_arrow(
    recipe: &str,
    leaves: &BTreeMap<String, Witness>,
    params: &[Witness],
    ret: Witness,
    label: &str,
) -> Result {
    let domain = params
        .iter()
        .rev()
        .cloned()
        .reduce(|tail, param| Witness::pair("Product", param, tail))
        .ok_or("empty Swift parameters")?;
    require(
        swift_witness(recipe, leaves, label)? == Witness::pair("Function", domain, ret),
        label,
    )
}
