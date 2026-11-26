import app.App;
import app.AppHost;
public final class Driver implements AppHost {
  @Override public AppHost.Api api() { return new AppHost.Api() {
    @Override public void getClass__() {}
    @Override public void getClass_() {}
  }; }
  public static void main(String[] args) {
    App.create(new Driver());
    System.out.println("only the newly illegal method moves");
  }
}
