import names.Shapes;

public final class UnexpectedUnitArgument {
  Shapes.Api.Types.Token<String> wrong() {
    return new Shapes.Api.Types.Token<>(new Shapes.Unit());
  }
}
