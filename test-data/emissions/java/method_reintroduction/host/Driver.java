import app.App;
import app.AppHost;
public final class Driver implements AppHost {
  int acquired;
  @Override public AppHost.Api api() { acquired++; return () -> {}; }
  public static void main(String[] args) {
    var host = new Driver();
    App.create(host);
    if (host.acquired != 1) throw new AssertionError("provider acquisition");
    System.out.println("reintroduced method starts a new naming episode");
  }
}
