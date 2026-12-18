import app.App;
import app.AppHost;
public final class Driver implements AppHost {
  @Override public AppHost.Api api() { return new AppHost.Api() {
    @Override public void getClass__() {}
    @Override public void getClass_() {}
  }; }
  public static void main(String[] args) {
    var api = App.create(new Driver()).api;
    api.notify_();
    Object token = new Object();
    api.native_();
    if (api.native__(token) != token) throw new AssertionError("keyword lost its recorded name");
    if (api.notify__(token) != token) throw new AssertionError("lost recorded name");
    api.toString__();
    if (api.toString_() == null) throw new AssertionError("sibling was displaced");
    System.out.println("only the newly illegal method moves");
  }
}
