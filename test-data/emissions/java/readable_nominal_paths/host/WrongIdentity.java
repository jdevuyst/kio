import names.Shapes;
public final class WrongIdentity {
  Shapes.Api.Token<String> wrong(Shapes.Api.Types.Token<String> value) { return value; }
}
