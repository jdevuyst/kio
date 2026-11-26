import app.AppHost;
import app.Shapes;
abstract class ObsoleteBoxFrom implements AppHost.Api<Integer, String> {
  @Override public <T> Shapes.Apply1<Shapes.Api.Box, T> boxFromKio_(Object value) { return Shapes.Api.Box.Storage.fromNative(value); }
}
