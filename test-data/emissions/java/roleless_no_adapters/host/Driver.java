import app.App;
import app.AppHost;
import app.Shapes;
public final class Driver implements AppHost<Integer, String>, AppHost.Api<Integer, String> {
  @Override public AppHost.Api<Integer, String> api() { return this; }
  @Override public Integer numberFromKio(Integer value) { return value + 1; }
  @Override public Integer numberToKio(Integer value) { return value - 1; }
  @Override public Integer boxFromKio() { return 9; }
  public static void main(String[] args) {
    var app = App.create(new Driver());
    if (app.api.run() != 9 || app.api.literal() != 43) throw new AssertionError("role adapter or function");
    Object opaque = new Object();
    Shapes.Apply1<Shapes.Api.Box, String> box = Shapes.Api.Box.Storage.fromNative(opaque);
    if (Shapes.Api.Box.Storage.toNative(box) != opaque) throw new AssertionError("storage identity");
    System.out.println("only role adapters are required");
  }
}
