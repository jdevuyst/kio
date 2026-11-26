module Main where
import Context (App)
import qualified RowViews.Source as Api
reveal :: Api.Access App IO -> String
reveal = Api.writeOnly
main :: IO ()
main = pure ()
