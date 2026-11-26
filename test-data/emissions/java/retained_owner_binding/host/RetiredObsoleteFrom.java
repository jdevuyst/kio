import app.AppHost;
import app.Shapes;
@SuppressWarnings("deprecation")
abstract class RetiredObsoleteFrom implements AppHost.Retired<String> {
  @Override public <T> Shapes.Apply1<Shapes.Retired.H, T> hFromKio(Object value) { throw new AssertionError("unused retained adapter"); }
}
