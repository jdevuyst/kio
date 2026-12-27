import grouped.Grouped;
import grouped.Shapes;

final class UnsafeCast {
  static Shapes.Product<Integer, String> read(Grouped<Integer, String, Boolean> pkg, Object value) {
    return (Shapes.Product<Integer, String>) pkg.api.generic(value);
  }
}
