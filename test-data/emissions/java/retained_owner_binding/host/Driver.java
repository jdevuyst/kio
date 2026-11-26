import app.App;
import app.AppHost;
import app.Shapes;
public final class Driver {
  @SuppressWarnings("deprecation")
  static final class OldHost implements AppHost<String> {
    int calls;
    static final class RetiredOwner implements AppHost.Retired<String> {
      @Override public void gone(Shapes.Apply1<Shapes.Retired.H, Shapes.Unit> value, Shapes.Retired.Gone other) { throw new AssertionError("retired method invoked"); }
    }
    @Override public AppHost.Retired<String> retired() { throw new AssertionError("retired owner acquired"); }
    @Override public AppHost.Current<String> current() { return () -> calls++; }
  }
  public static void main(String[] args) {
    var host = new OldHost();
    App.create(host).current.run();
    if (host.calls != 1) throw new AssertionError("live calls");
    System.out.println("retained binding keeps its owner");
  }
}
