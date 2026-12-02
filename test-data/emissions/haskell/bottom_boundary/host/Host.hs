{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, PackageImports #-}
module Main where
import qualified Data.Void
import qualified "bottom-boundary" BottomAbi as P
import qualified "bottom-boundary" BottomAbi.Host.Modules.Api as Host
import qualified "bottom-boundary" BottomAbi.Modules.Api as Api

data Context = Context
instance Host.Host Context IO where
  stop _ = error "unreachable stop"
  discard _ value = Data.Void.absurd value
  inspect _ ((), impossible) = Data.Void.absurd impossible
  branch _ = pure (Left ())

main :: IO ()
main = do
  let package = P.create Context
      discard :: Data.Void.Void -> IO ()
      discard = Api.discardPublic package
      inspect :: ((), Data.Void.Void) -> IO ()
      inspect = Api.inspectPublic package
  discard `seq` inspect `seq` pure ()
  value <- Api.branchPublic package
  case value of
    Left () -> Api.main package
    Right impossible -> Data.Void.absurd impossible
