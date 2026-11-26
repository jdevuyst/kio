import app.AppHost;
import app.Shapes;
@SuppressWarnings("deprecation")
abstract class RetiredGoneTo implements AppHost.Retired<String> {
  @Override public Object goneToKio(Shapes.Retired.Gone value) { throw new AssertionError("unused retained adapter"); }
}
