import app.App;
import app.AppHost;
public final class Before implements AppHost {
  @Override public AppHost.Api api() { return new AppHost.Api() { @Override public void hFromKio_() {} }; }
  public static void main(String[] args) { App.create(new Before()); }
}
