# Standalone snippet

A snippet marked `{}` is a complete Kio program — an optional
`bridge { … }` glob, a module header, optional module-level `host`
declarations, and a module body.

```kio {}
bridge {
  kiodoc;
}

mod kiodoc;

host type S role(str);
host fn print(p0: S) -> .;

pub fn greet() { print("hi\n") }
```

A fence with just the language tag checks another independent module.

```kio
mod sample;

pub fn identity(x: .) { x }
```
