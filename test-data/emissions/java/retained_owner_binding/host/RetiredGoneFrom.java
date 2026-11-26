import app.AppHost;
import app.Shapes;
@SuppressWarnings("deprecation")
abstract class RetiredGoneFrom implements AppHost.Retired<String> {
  @Override public Shapes.Retired.Gone goneFromKio(Object value) { throw new AssertionError("unused retained adapter"); }
}
