import names.Shapes;

public final class UnexpectedAppliedUnitArgument {
  Shapes.Apply1<Shapes.Api.Phantom<String>, Integer> wrong() {
    return Shapes.Api.Phantom.of(new Shapes.Unit());
  }
}
