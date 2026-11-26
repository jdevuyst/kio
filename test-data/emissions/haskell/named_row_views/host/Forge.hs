module Main where
import Context (App)
import qualified RowViews.Source as Api
forge :: Api.WriteOnly App IO -> Api.Secret App IO -> Api.Access App IO
forge w o = Api.Access "forged" w o
main :: IO ()
main = pure ()
