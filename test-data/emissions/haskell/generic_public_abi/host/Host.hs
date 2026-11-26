{-# LANGUAGE EmptyDataDecls #-}
{-# LANGUAGE FlexibleInstances #-}
{-# LANGUAGE ImpredicativeTypes #-}
{-# LANGUAGE KindSignatures #-}
{-# LANGUAGE MultiParamTypeClasses #-}
{-# LANGUAGE PatternSynonyms #-}
{-# LANGUAGE RankNTypes #-}
{-# LANGUAGE TypeApplications #-}
{-# LANGUAGE TypeFamilies #-}

module Host where

import Data.Kind (Type)
import qualified PublicAbi as P
import qualified PublicAbi.Host.Modules.Api as HostApi
import qualified PublicAbi.Host.Modules.Origin as HostOrigin
import qualified PublicAbi.Modules.Api as Api
import qualified PublicAbi.Modules.Origin as Origin
import qualified PublicAbi.Modules.Caller as Caller
import qualified PublicAbi.Modules.Tree as Tree
import qualified PublicAbi.Modules.Other_tree as OtherTree
import qualified PublicAbi.Types.Modules.Api.Write_only as WriteOnly
import qualified PublicAbi.Types.Modules.Api.Read_only as ReadOnly
import qualified PublicAbi.Types.Modules.Api.Pair as Pair
import qualified PublicAbi.Types.Modules.Api.Pair_endo as PairEndo
import qualified PublicAbi.Types.Modules.Api.Pack as Pack
import qualified PublicAbi.Types.Modules.Origin.Box as Box
import qualified PublicAbi.Types.Modules.Tree.Tree as TreeType
import qualified PublicAbi.Types.Modules.Tree.Alpha as Alpha
import qualified PublicAbi.Types.Modules.Tree.Beta as Beta
import qualified PublicAbi.Interface.Views.Host.Modules.Api.Collision as HostCollision
import qualified PublicAbi.Interface.Views.Host.Modules.Api.Inspect as HostInspect
import qualified PublicAbi.Interface.Views.Host.Modules.Api.Shadow as HostShadow
import qualified PublicAbi.Interface.Views.Host.Modules.Api.Relay_pack as HostRelay
import qualified PublicAbi.Interface.Views.Exports.Modules.Api.Preserve_pair as Preserve
import qualified PublicAbi.Interface.Views.Exports.Modules.Api.Run_pair_endo as RunEndo
import qualified PublicAbi.Interface.Views.Exports.Modules.Api.Apply_given as ApplyGiven
import qualified PublicAbi.Interface.Views.Exports.Modules.Api.Relay_packed as Relay
import qualified PublicAbi.Interface.Views.Exports.Modules.Caller.Qualified_nodes as Nodes
import qualified PublicAbi.Interface.Views.Exports.Modules.Caller.Qualified_node_payloads as NodePayloads
import qualified PublicAbi.Interface.Views.Exports.Modules.Tree.Branch_wrapped as TreeBranch
import qualified PublicAbi.Interface.Views.Exports.Modules.Other_tree.Branch_wrapped as OtherBranch
import qualified PublicAbi.Interface.Views.Exports.Modules.Tree.Leaf_wrapped as Leaf
import qualified PublicAbi.Interface.Views.Members.Modules.Origin.Box.Get as BoxGet
import qualified PublicAbi.Interface.Views.Members.Modules.Tree.Tree.Mk as TreeMk
import qualified PublicAbi.Interface.Views.Members.Modules.Tree.Tree.Get as TreeGet
import qualified PublicAbi.Interface.Views.Members.Modules.Tree.Alpha.Mk as AlphaMk
import qualified PublicAbi.Interface.Views.Members.Modules.Tree.Alpha.Get as AlphaGet
import qualified PublicAbi.Interface.Views.Members.Modules.Tree.Beta.Mk as BetaMk
import qualified PublicAbi.Interface.Views.Members.Modules.Tree.Beta.Get as BetaGet

data HostTypes = HostTypes

hostExchange
  :: forall (a :: Type) (b :: Type)
   . (a, b)
  -> IO (Either b a)
hostExchange (_, b) = pure (Left b)

hostPreserve
  :: forall (f :: Type -> Type) (a :: Type) (b :: Type)
   . f (a, b)
  -> IO (f (a, b))
hostPreserve = pure

hostCollision
  :: forall (a :: Type)
   . (a, a)
  -> IO (HostCollision.Result HostTypes IO a)
hostCollision (left, right) =
  pure (HostCollision.Result left right)

hostInspect
  :: forall (f :: Type -> Type)
   . ( forall (a :: Type)
     . IO
         ( forall (b :: Type)
         . IO
             ( f (HostInspect.CallbackInput'TypeArg1 HostTypes IO a b)
            -> IO (f (HostInspect.Input'CallbackResult'TypeArg1 HostTypes IO a b))
             )
         )
     )
  -> IO ()
hostInspect _ = pure ()

hostShadow
  :: forall (outer :: Type)
   . ( forall (inner :: Type)
     . IO
         ( (inner, inner)
        -> IO (HostShadow.Input'CallbackResult HostTypes IO inner)
         )
     )
  -> IO ()
hostShadow _ = pure ()

hostRelayPack
  :: forall (a :: Type)
   . (Api.Pack HostTypes IO a, a)
  -> IO (HostRelay.Result HostTypes IO a)
hostRelayPack (carrier, _) =
  pure (HostRelay.IsPack carrier)

hostOriginPreserve
  :: forall (a :: Type)
   . Origin.Box HostTypes IO a
  -> IO (Origin.Box HostTypes IO a)
hostOriginPreserve = pure

instance HostApi.Host HostTypes IO where
  exchange _ = hostExchange
  preserve _ = hostPreserve
  collision _ = hostCollision
  inspect _ = hostInspect
  shadow _ = hostShadow
  relayPack _ = hostRelayPack
instance HostOrigin.Host HostTypes IO where
  preserve _ = hostOriginPreserve

package :: P.Package HostTypes IO
package = P.create HostTypes

pair
  :: (Int, String)
pair = (7, "seven")

round_trip :: IO (Int, String)
round_trip = do
  wrapped <- Pair.mk package (7, "seven")
  (number, text) <-
    Pair.get package wrapped
  pure (number, text)

swapped :: IO String
swapped = do
  result <- Api.exchangePair package (7, "seven")
  case result of
    Left text -> pure text
    Right number -> pure (show number)

hktRoundTrip :: IO (Int, String)
hktRoundTrip = do
  result <- Api.preservePair package (Just pair)
  case result of
    Just (Preserve.Result'TypeArg1 number text) ->
      pure (number, text)
    Nothing -> pure (0, "missing")

-- The public declaration is the actual nominal head, not an unsaturated
-- synonym: it can be passed directly as the higher-kinded F parameter.
nominalHktRoundTrip :: IO ((Int, String), (Int, String))
nominalHktRoundTrip = do
  wrapped <- Box.mk package (pair, (11, "eleven"))
  result <- preserveNominal wrapped
  Box.get package result
  where
    preserveNominal
      :: Origin.Box HostTypes IO (Int, String)
      -> IO (Origin.Box HostTypes IO (Int, String))
    preserveNominal = Api.preservePair package

dictionaryRoundTrip :: IO (Int, String)
dictionaryRoundTrip = do
  result <- Api.runPairEndo package (Just pair)
  case result of
    Just (RunEndo.Result'TypeArg1 number text) ->
      pure (number, text)
    Nothing -> pure (0, "missing")

dictionaryMemberRoundTrip :: IO (Int, String)
dictionaryMemberRoundTrip = do
  dictionary <- PairEndo.mk package pure
  result <- Api.applyGiven package dictionary (Just pair)
  case result of
    Just (ApplyGiven.Result'TypeArg1 number text) ->
      pure (number, text)
    Nothing -> pure (0, "missing")

originRoundTrip :: IO (Int, Int)
originRoundTrip = do
  wrapped <-
    Box.mk
      package
      (7, 11)
  result <-
    Caller.preserveOrigin
      package
      wrapped
  BoxGet.Result first second <-
    Box.get
      package
      result
  pure (first, second)

treeRoundTrip :: IO ()
treeRoundTrip = do
  value <-
    TreeType.mk
      package
      (TreeMk.First ())
  payload <- TreeType.get package value
  case payload of
    TreeGet.First () -> pure ()
    TreeGet.IsTree _ -> error "unexpected recursive arm"
  _ <- Tree.keep package value
  TreeBranch.Result _ () <-
    Tree.branchWrapped package
  OtherBranch.Result _ () <-
    OtherTree.branchWrapped package
  pure ()

leafRoundTrip :: IO ()
leafRoundTrip = do
  result <- Tree.leafWrapped package
  case result of
    Leaf.First () -> pure ()
    Leaf.IsLeaf _ -> error "unexpected recursive leaf arm"

qualifiedNodeRoundTrip :: IO ()
qualifiedNodeRoundTrip = do
  Nodes.Result left right <-
    Caller.qualifiedNodes package
  NodePayloads.Result _ _ <-
    Caller.qualifiedNodePayloads package left right
  pure ()

mutualRecursiveRoundTrip :: IO ()
mutualRecursiveRoundTrip = do
  alpha <-
    Alpha.mk
      package
      (AlphaMk.First ())
  AlphaGet.First () <-
    Alpha.get package alpha
  beta <-
    Beta.mk
      package
      (BetaMk.First ())
  BetaGet.First () <-
    Beta.get package beta
  pure ()

packed
  :: IO
       ( Api.Pack
           HostTypes
           IO
           Int
       )
packed =
  Pack.mk
    package
    (7, "hidden")

visible
  :: forall (u :: Type)
   . IO
       ( (Int, u)
      -> IO Int
       )
visible =
  pure $ \(number, _) ->
    pure number

unpacked :: IO Int
unpacked = do
  value <- packed
  Pack.get package value visible

nestedPacked
  :: IO
       ( Api.Pack
           HostTypes
           IO
           ((), ())
       )
nestedPacked =
  Pack.mk
    package
    (((), ()), "nested")

nestedVisible
  :: forall (u :: Type)
   . IO
       ( (((), ()), u)
      -> IO ()
       )
nestedVisible = pure $ \(((), ()), _) -> pure ()

nestedPackRoundTrip :: IO ()
nestedPackRoundTrip = do
  value <- nestedPacked
  kept <- Api.keepNestedPack package value
  Pack.get package kept nestedVisible

relayed :: IO Int
relayed = do
  value <- packed
  result <-
    Api.relayPacked
      package
      (value, 13)
  case result of
    Relay.First _ -> pure 0
    Relay.IsPack carrier ->
      Pack.get package carrier visible

main :: IO ()
main = do
  w <- WriteOnly.mk package
  r <- Api.makeReadOnly package
  (w2, r2) <- Api.keepMixed package (w, r)
  () <- Api.readWriteOnly package w2
  () <- ReadOnly.get package r2
  leftChoice <- Api.keepChoice package (Left w)
  case leftChoice of
    Left v -> Api.readWriteOnly package v
    Right v -> ReadOnly.get package v
  choice <- Api.keepChoice package (Right r)
  case choice of
    Right v -> ReadOnly.get package v
    Left v -> Api.readWriteOnly package v
  check "round trip" (7, "seven") =<< round_trip
  check "swap" "seven" =<< swapped
  check "HKT round trip" (7, "seven") =<< hktRoundTrip
  check "nominal head as F" ((7, "seven"), (11, "eleven")) =<< nominalHktRoundTrip
  check "dictionary round trip" (7, "seven") =<< dictionaryRoundTrip
  check "dictionary member round trip" (7, "seven") =<< dictionaryMemberRoundTrip
  check "qualified host scheme" (7, 11) =<< originRoundTrip
  check "existential unpack" 7 =<< unpacked
  check "nested existential round trip" 7 =<< relayed
  nestedPackRoundTrip
  treeRoundTrip
  leafRoundTrip
  qualifiedNodeRoundTrip
  mutualRecursiveRoundTrip

check :: (Eq a, Show a) => String -> a -> a -> IO ()
check label expected actual
  | expected == actual = pure ()
  | otherwise = error (label ++ ": expected " ++ show expected ++ ", got " ++ show actual)
