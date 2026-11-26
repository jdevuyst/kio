import app.App;
import app.AppHost;
public final class Driver implements AppHost<Integer> {
  int calls;
  @Override public AppHost.ApiChild_ <Integer> apiChild_() { return () -> calls++; }
  @Override public AppHost.Types<Integer> types() { return new AppHost.Types<>() {
    @Override public Integer hFromKio(Integer value) { return value; }
    @Override public Integer hToKio(Integer value) { return value; }
  }; }
  public static void main(String[] args) {
    var host = new Driver();
    App.create(host).api.child.run();
    if (host.calls != 1) throw new AssertionError("live owner");
    System.out.println("survivor keeps its suffix after an owner is suppressed");
  }
}
