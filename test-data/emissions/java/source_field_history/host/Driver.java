import app.App;
public final class Driver {
  public static void main(String[] args) {
    var pkg = App.create();
    pkg.java__.live();
    System.out.println("sealed Java field name survives retirement");
  }
}
