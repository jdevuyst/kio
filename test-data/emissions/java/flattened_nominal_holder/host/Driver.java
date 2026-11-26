import app.Shapes;

public final class Driver {
  public static void main(String[] args) {
    var token = new Shapes.KioNominal_Newtype_H06b3da24df5074f2();
    var pair = new Shapes.Product<>(token, token);
    if (pair.left() != pair.right()) throw new AssertionError("different tokens");
    System.out.println("flattened declaration leaves product support in place");
  }
}
