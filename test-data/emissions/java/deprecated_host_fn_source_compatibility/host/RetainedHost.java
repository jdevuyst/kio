import app.App;
import app.AppHost;
import app.Shapes;

public final class RetainedHost {
  private static final class LiveHost implements AppHost<String>, AppHost.Api<String> {
    @Override public AppHost.Api<String> api() { return this; }
    @Override
    public String strFromKio(String value) {
      return value;
    }

    @Override
    public String strToKio(String value) {
      return value;
    }

    @Override
    public String open() {
      return "live";
    }
  }

  @SuppressWarnings("deprecation")
  private static final class OldHost implements AppHost<String>, AppHost.Api<String> {
    @Override public AppHost.Api<String> api() { return this; }
    @Override
    public String strFromKio(String value) {
      return value;
    }

    @Override
    public String strToKio(String value) {
      return value;
    }

    @Override
    public String open() {
      return "old host";
    }

    @Override
    public void log(String value) {
      throw new AssertionError("removed log method dispatched");
    }

    @Override
    public Shapes.Sum<Shapes.Sum<String, String>, String> archived(
        String head, Shapes.Sum<String, String> value) {
      throw new AssertionError("removed archived method dispatched");
    }

    @Override
    public String archivedGrouped(Shapes.Product<String, String> pair) {
      throw new AssertionError("removed grouped method dispatched");
    }

    @Override
    public String archivedTuple(Shapes.Product<String, Shapes.Product<String, String>> triple) {
      throw new AssertionError("removed tuple method dispatched");
    }
  }

  @SuppressWarnings("deprecation")
  private static Shapes.Sum<Shapes.Sum<String, String>, String> retainedSourceMustCompile(AppHost.Api<String> host) {
    host.log("old");
    host.archivedGrouped(new Shapes.Product<>("left", "right"));
    host.archivedTuple(Shapes.Product.of("first", "second", "third"));
    return host.archived("head", new Shapes.Left<String, String>("left"));
  }

  private static void assertDeprecated(String methodName) {
    for (var method : AppHost.Api.class.getMethods()) {
      if (method.getName().equals(methodName)
          && method.isAnnotationPresent(Deprecated.class)) {
        return;
      }
    }
    throw new AssertionError(methodName + " is not marked @Deprecated");
  }

  private static void assertLiveExport(AppHost<String> host, String expected) {
    App<String> pkg = App.create(host);
    if (!expected.equals(pkg.api.echo(expected))) {
      throw new AssertionError("live export returned the wrong value");
    }
  }

  public static void main(String[] args) throws ReflectiveOperationException {
    assertDeprecated("log");
    assertDeprecated("archived");
    assertDeprecated("archivedGrouped");
    assertDeprecated("archivedTuple");
    var product = Shapes.Product.class;
    var view = product.getMethod("asTuple3", product);
    var factory = product.getMethod("of", Object.class, Object.class, Object.class);
    if (!view.isAnnotationPresent(Deprecated.class)
        || !view.getReturnType().isAnnotationPresent(Deprecated.class)
        || !factory.isAnnotationPresent(Deprecated.class)) {
      throw new AssertionError("retired product operations need deprecation");
    }
    assertLiveExport(new LiveHost(), "live");
    assertLiveExport(new OldHost(), "old host");
  }
}
