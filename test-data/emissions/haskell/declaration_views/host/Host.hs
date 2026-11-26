{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, ImpredicativeTypes, PatternSynonyms, RankNTypes, TypeApplications, TypeFamilies #-}
module Main where
import Control.Monad (unless)
import Data.IORef (newIORef, modifyIORef', readIORef)
import qualified SubstitutionStableHostShapes.Interface.Views.Host.Modules.Api.Direct_product as Pair
import qualified SubstitutionStableHostShapes.Interface.Views.Host.Modules.Api.Direct_sum as Reply
import qualified SubstitutionStableHostShapes.Interface.Views.Host.Modules.Api.Rank_product as Ranked
import qualified SubstitutionStableHostShapes.Interface.Views.Host.Modules.Api.Echo_pair as Echo
import qualified SubstitutionStableHostShapes.Interface.Views.Exports.Modules.Api.Repeated as Repeated
import qualified SubstitutionStableHostShapes.Interface.Views.Exports.Modules.Api.Qualified as Qualified
import qualified SubstitutionStableHostShapes.Types.Modules.Other.Item as OtherItem
import qualified SubstitutionStableHostShapes.Modules.Api as Api
import qualified SubstitutionStableHostShapes.Interface.Views.Exports.Modules.Api.Callback_single as Callback
import qualified SubstitutionStableHostShapes.Interface.Views.Exports.Modules.Api.Callback_double as Callbacks
import qualified SubstitutionStableHostShapes.Interface.Views.Exports.Modules.Api.Callback_grouped as Grouped
import SubstitutionStableHostShapes.Host.Modules.Other (Types(..))
import qualified SubstitutionStableHostShapes.Host.Modules.Other as Other
import qualified SubstitutionStableHostShapes as P
import qualified SubstitutionStableHostShapes.Types.Modules.Api.Item as Item
import SubstitutionStableHostShapes.Host.Modules.Api (Types(..))
import qualified SubstitutionStableHostShapes.Host.Modules.Api as H

data Context = Context
instance H.Types Context where
  type Box Context = Maybe
  type Token Context = String
instance Other.Types Context where
  type OtherToken Context = String
instance H.Host Context IO where
  aliasRankProduct _ = pure
  aliasRankSum _ = pure
  choiceSeed _ = pure Nothing
  directProduct _ = pure
  directSum _ = pure
  echoPair _ = pure
  genericProduct _ = pure
  genericSum _ = pure
  newtypeRankProduct _ = pure
  newtypeRankSum _ = pure
  pairSeed _ = pure Nothing
  rankProduct _ = pure
  rankSum _ = pure
  scopedApplication _ = pure
  stagedHost _ _ = pure (pure (pure (\(_, x) -> pure x)))
  tie _ _ = pure

relay :: f a -> f a
relay = id

describe :: Either Int (Either Bool Char) -> String
describe reply = case reply of
  Reply.First n -> show n
  Reply.Second b -> show b
  Reply.Third c -> [c]

poly :: forall a. IO (a -> IO a)
poly = pure pure

main :: IO ()
main = do
  let x = Pair.Result (7 :: Int) False 'x'
      Pair.Result n b c = x
      wrapped = relay (Just x)
      fromWrapped = case wrapped of Just (Pair.Result a _ _) -> a; Nothing -> 0
      native = (7 :: Int, (False, 'x'))
      rank = Ranked.Result poly ()
  unless (x == native && n == 7 && not b && c == 'x' && Pair.resultSecond x == False &&
          fromWrapped == 7 && map describe [Reply.First 1, Reply.Second True, Reply.Third 'q'] == ["1", "True", "q"])
    (error "view mismatch")
  value <- case rank of Ranked.Result f () -> f @Bool >>= (\g -> g True)
  let correlated :: Echo.Result Context IO
      correlated = Echo.Result "chosen" (pure (\_ -> pure "chosen"))
  selected <- case correlated of Echo.Result outer f -> f @Int >>= (\g -> g 3) >>= (\v -> pure (outer, v))
  unless (value && selected == ("chosen", "chosen")) (error "rank-N view mismatch")
  let package = P.create Context :: P.Package Context IO
  a <- Item.mk package "one"
  b' <- Item.mk package "two"
  c' <- Item.mk package "three"
  let repeated = Repeated.Result a b' c'
  first <- Item.get package (Repeated.result'Item repeated)
  second <- Item.get package (Repeated.result'At'api'Item repeated)
  third <- Item.get package (Repeated.resultThird repeated)
  unless ([first, second, third] == ["one", "two", "three"]) (error "key collision")
  other <- OtherItem.mk package "other"
  let qualified = Qualified.Result a other c'
  qa <- Item.get package (Qualified.result'Item qualified)
  qb <- OtherItem.get package (Qualified.result'At'other'Item qualified)
  qc <- Item.get package (Qualified.result'At'api'Item qualified)
  unless ([qa, qb, qc] == ["one", "other", "three"]) (error "qualified key collision")
  events <- newIORef []
  let single :: ((), ()) -> IO ()
      single (Callback.CallbackInput () ()) = modifyIORef' events (++ ["single"])
  Api.callbackSingle package single "value"
  Api.callbackDouble package
    (\(Callbacks.Arg1'CallbackInput () ()) -> modifyIORef' events (++ ["first"]))
    (\(Callbacks.Arg2'CallbackInput () ()) -> modifyIORef' events (++ ["second"]))
  observed <- readIORef events
  unless (observed == ["single", "first", "second"]) (error "callback effects changed")
  grouped <- Api.callbackGrouped package
    (\(Grouped.CallbackInput (a1, b1) c1) -> pure (a1 ++ b1 ++ c1)) "a" "b" "c"
  unless (grouped == "abc") (error "callback grouping changed")
  putStrLn "declaration views ok"
