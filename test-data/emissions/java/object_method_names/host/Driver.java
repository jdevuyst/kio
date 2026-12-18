import app.App;
import app.AppHost;

public final class Driver implements AppHost {
  private final StringBuilder trace = new StringBuilder();
  private final Integer token = Integer.valueOf(1024);

  @Override public AppHost.Class class__() { return () -> trace.append("module"); }
  @Override public AppHost.Class_ class_() { return () -> trace.append("sibling"); }
  @Override public AppHost.Clone clone_() { return new AppHost.Clone() {
    @Override public void equals() {}
    @Override public <T> void getClass(T value) {}
    @Override public <T> void wait(T value) {
      if (value != token) throw new AssertionError("lost argument");
      trace.append("boxed");
    }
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
    @Override public void native__() { trace.append("keyword"); }
    @Override public void native_() { trace.append("literal"); }
    @Override public void wait__() { trace.append("first"); }
    @Override public void wait_() { trace.append("second"); }
  }; }
  public static void main(String[] args) {
    var driver = new Driver();
    var app = App.create(driver);
    app.class__.run();
    app.class_.run();
    app.api.ping();
    app.clone.relay(driver.token);
    app.exposed.native_();
    app.exposed.native__();
    if (app.exposed.native___(driver.token) != driver.token)
      throw new AssertionError("keyword captured a sibling");
    app.exposed.clone_();
    app.exposed.finalize_();
    app.exposed.getClass_();
    app.exposed.hashCode_();
    app.exposed.notify_();
    app.exposed.notifyAll_();
    app.exposed.toString_();
    if (app.exposed.wait__(driver.token) != driver.token) throw new AssertionError("wrong sibling");
    app.exposed.wait_();
    if (app.exposed.wait___() == null)
      throw new AssertionError("wrong wait method");
    if (app.exposed.equals_(driver.token) != driver.token ||
        app.overloads.getClass(driver.token) != driver.token ||
        app.overloads.wait(driver.token) != driver.token)
      throw new AssertionError("wrong overload");
    app.overloads.equals();
    if (app.overloads.clone_() == null) throw new AssertionError("clone lost its result");
    if (!"modulesiblingfirstsecondkeywordliteralboxed".contentEquals(driver.trace)) throw new AssertionError(driver.trace);
    System.out.println("inherited method names remain legal");
  }
}
