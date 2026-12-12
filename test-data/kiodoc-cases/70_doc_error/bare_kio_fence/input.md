# Invalid standalone module

```kio
mod sample;

host type S role(str);
host type I role(i32);

pub fn greet() -> S { 42[I] }
```
