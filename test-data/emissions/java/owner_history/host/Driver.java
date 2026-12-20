import app.App;
import app.AppHost;

public final class Driver {
  static final class Live implements AppHost {
    int calls;
    @Override public AppHost.ApiChild_ apiChild_() { return () -> calls++; }
  }
  @SuppressWarnings("deprecation")
  static final class Old implements AppHost {
    int calls;
    @Override public AppHost.ApiChild apiChild() { throw new AssertionError("retired owner acquired"); }
    @Override public AppHost.ApiChild_ apiChild_() { return () -> calls++; }
  }
  public static void main(String[] args) {
    var live = new Live();
    var old = new Old();
    App.Api.Child child = App.create(live).api.child;
    child.run();
    App.create(old).api.child.run();
    if (live.calls != 1 || old.calls != 1) throw new AssertionError("live owner");
    System.out.println("sealed owner collision retains its names");
  }
}
