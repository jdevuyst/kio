import app.App;
import app.AppHost;

public final class Driver {
  @SuppressWarnings("deprecation")
  static final class OldHost implements AppHost {
    int calls;
    static final class RetiredOwner implements AppHost.Retired {
      @Override public void gone() { throw new AssertionError("retired method invoked"); }
    }
    @Override public AppHost.Retired retired() { throw new AssertionError("retired owner acquired"); }
    @Override public AppHost.Current current() { return () -> calls++; }
  }
  static final class LiveHost implements AppHost {
    int calls;
    @Override public AppHost.Current current() { return () -> calls++; }
  }
  public static void main(String[] args) {
    var oldHost = new OldHost();
    App.create(oldHost).current.run();
    var liveHost = new LiveHost();
    App.create(liveHost).current.run();
    if (oldHost.calls != 1 || liveHost.calls != 1) throw new AssertionError("live calls");
    System.out.println("retired owner remains optional and is never acquired");
  }
}
