import app.App;
import app.AppHost;
import app.Shapes;
import app.Shapes.Callbacks.Token;
import app.Shapes.Callbacks_.PreviousMapper;

@SuppressWarnings("deprecation")
public final class Driver implements AppHost, AppHost.Api {
  private int calls;
  @Override public AppHost.Api api() { return this; }
  @Override public void previous(PreviousMapper mapper) {
    if (!mapper.<String>advance().apply("kept").equals("kept")) throw new AssertionError();
    calls++;
  }
  public static void main(String[] args) {
    var host = new Driver();
    int[] advances = {0};
    var mapper = new PreviousMapper() {
      public <A> Shapes.Fn1<A, A> advance() { advances[0]++; return value -> value; }
    };
    var token = new Token();
    host.previous(mapper);
    if (App.create(host).api.applyIt(mapper, token).value() == null || host.calls != 1 || advances[0] != 2) {
      throw new AssertionError("retained or live callback differs");
    }
    System.out.println("sealed callback name ok");
  }
}
