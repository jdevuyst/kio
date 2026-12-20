import app.App;
public final class Driver {
  public static void main(String[] args) {
    var pkg = App.create();
    App.Java live = pkg.java__;
    live.live();
    App.Myapi first = pkg.myapi;
    App.MyApi_ second = pkg.myApi;
    App.App_.App__ third = pkg.app.app;
    first.first();
    second.second();
    third.third();
    System.out.println("sealed Java field name survives retirement");
  }
}
