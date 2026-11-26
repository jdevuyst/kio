import row_probe.Shapes;

final class Negative {
  static String secret(Shapes.Api.WithSecret<String> row) {
    return row.secret();
  }

  static void protectedConstruction() {
    Shapes.Api.WithProtected.of("Ada", "hidden");
  }
}
