import app.AppHost;
import app.Shapes;
abstract class ObsoletePlainFrom implements AppHost.Api<Integer, String> {
  @Override public String plainFromKio(Object value) { return (String) value; }
}
