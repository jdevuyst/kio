import retention.Retention;
import retention.Shapes;

@SuppressWarnings("deprecation")
public final class Driver {
  private static void retained(Class<?> type) {
    if (!type.isAnnotationPresent(Deprecated.class)) throw new AssertionError(type + " is not deprecated");
  }

  private static void live(Class<?> type) {
    if (type.isAnnotationPresent(Deprecated.class)) throw new AssertionError(type + " inherited deprecation");
  }

  public static void main(String[] args) {
    Retention.create().api.unit();
    retained(Shapes.Retired.class);
    retained(Shapes.Retired.Deep.class);
    retained(Shapes.Retired.Deep.Gone.class);
    retained(Shapes.Shared.Removed.class);
    retained(Shapes.Shared.Removed.Forgotten.class);
    live(Shapes.Shared.class);
    live(Shapes.Shared.Current.class);
    live(Shapes.Shared.Current.Token.class);
    if (!Shapes.Retired.Deep.Gone.class.isInterface()) throw new AssertionError("retained nullary carrier");
    new Shapes.Shared.Current.Token().value();
    System.out.println("retained nominal holder provenance ok");
  }
}
