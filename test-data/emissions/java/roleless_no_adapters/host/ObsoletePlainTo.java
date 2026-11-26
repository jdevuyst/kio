import app.AppHost;
import app.Shapes;
abstract class ObsoletePlainTo implements AppHost.Api<Integer, String> {
  @Override public Object plainToKio(String value) { return value; }
}
