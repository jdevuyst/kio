import app.App;
import app.AppHost;
public final class Driver implements AppHost {
  @Override public AppHost.FooBar fooBar() { return () -> {}; }
  @Override public AppHost.Foobar_ foobar() { return () -> {}; }
  public static void main(String[] args) {
    App.create(new Driver());
    System.out.println("provider classfiles remain casefold distinct");
  }
}
