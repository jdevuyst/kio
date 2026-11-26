import names.Shapes;
public final class HiddenPayload {
  Object wrong(Shapes.Api.Opaque<String> value) { return value.value(); }
}
