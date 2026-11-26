import app.AppHost;
import app.Shapes;
@SuppressWarnings("deprecation")
abstract class RetiredObsoleteTo implements AppHost.Retired<String> {
  @Override public <T> Object hToKio(Shapes.Apply1<Shapes.Retired.H, T> value) { throw new AssertionError("unused retained adapter"); }
}
