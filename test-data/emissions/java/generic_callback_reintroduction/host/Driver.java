import app.App;
import app.AppHost;
import app.Shapes;
import app.Shapes.Callbacks.CheckF;
import app.Shapes.Callbacks.RememberOther;

@SuppressWarnings("deprecation")
public final class Driver implements AppHost, AppHost.Api {
  @Override public AppHost.Api api() { return this; }
  @Override public void remember(RememberOther<Shapes.Unit> other) {
    other.<String>advance().apply("remembered");
  }
  public static void main(String[] args) {
    int[] calls = {0, 0};
    var identity = new CheckF() {
      public <T> Shapes.Fn1<T, T> advance() { return v -> { calls[0]++; return v; }; }
    };
    var discard = new RememberOther<Shapes.Unit>() {
      public <T> Shapes.Fn1<T, Shapes.Unit> advance() {
        return v -> { calls[1]++; return new Shapes.Unit(); };
      }
    };
    var host = new Driver();
    host.remember(discard);
    App.create(host).api.check(identity, discard);
    if (calls[0] != 1 || calls[1] != 2) throw new AssertionError("callback calls");
    System.out.println("callback reintroduction ok");
  }
}
