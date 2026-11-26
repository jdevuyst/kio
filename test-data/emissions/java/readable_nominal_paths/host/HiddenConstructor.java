import names.Shapes;
public final class HiddenConstructor {
  Shapes.Api.Opaque<String> wrong(String value) { return new Shapes.Api.Opaque<>(value); }
}
