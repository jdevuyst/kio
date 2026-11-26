import qualified Scoped
import qualified Scoped.Modules.A as A
import qualified Scoped.Modules.A.B as B

main :: IO ()
main = do
  row <- A.echo (Scoped.create ()) (B.Pair () ())
  print (B.one row, B.two row)
