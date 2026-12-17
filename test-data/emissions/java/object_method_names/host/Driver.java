import app.App;
import app.AppHost;

public final class Driver implements AppHost {
  private final StringBuilder trace = new StringBuilder();

  @Override public AppHost.Clone clone_() { return new AppHost.Clone() {
    @Override public void equals() {}
    @Override public <T> void getClass(T value) {}
    @Override public <T> void wait(T value) {}
  }; }
  @Override public AppHost.Finalize finalize_() { return () -> {}; }
  @Override public AppHost.Api api() { return new AppHost.Api() {
    @Override public void clone_() {}
    @Override public <T> void equals_(T value) {}
    @Override public void finalize_() {}
    @Override public void getClass_() {}
    @Override public void hashCode_() {}
    @Override public void notify_() {}
    @Override public void notifyAll_() {}
    @Override public void toString_() {}
    @Override public void wait__() { trace.append("first"); }
    @Override public void wait_() { trace.append("second"); }
  }; }
  public static void main(String[] args) {
    var driver = new Driver();
    App.create(driver).api.ping();
    if (!"firstsecond".contentEquals(driver.trace)) throw new AssertionError(driver.trace);
    System.out.println("inherited method names remain legal");
  }
}
