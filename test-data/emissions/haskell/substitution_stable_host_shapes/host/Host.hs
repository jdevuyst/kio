{-# LANGUAGE DataKinds #-}
{-# LANGUAGE EmptyDataDecls #-}
{-# LANGUAGE FlexibleInstances #-}
{-# LANGUAGE MultiParamTypeClasses #-}
{-# LANGUAGE ImpredicativeTypes #-}
{-# LANGUAGE KindSignatures #-}
{-# LANGUAGE PatternSynonyms #-}
{-# LANGUAGE RankNTypes #-}
{-# LANGUAGE ScopedTypeVariables #-}
{-# LANGUAGE TypeApplications #-}
{-# LANGUAGE TypeFamilies #-}
{-# LANGUAGE TypeOperators #-}

module Host where

import Data.Kind (Type)
import Data.Type.Equality ((:~:) (Refl))
import qualified SubstitutionStableHostShapes as P
import qualified SubstitutionStableHostShapes.Interface.Views.Host.Modules.Api.Scoped_application as V_scopedApplication
import qualified SubstitutionStableHostShapes.Interface.Views.Host.Modules.Api.Newtype_rank_sum as V_newtypeRankSum
import qualified SubstitutionStableHostShapes.Interface.Views.Host.Modules.Api.Newtype_rank_product as V_newtypeRankProduct
import qualified SubstitutionStableHostShapes.Interface.Views.Host.Modules.Api.Alias_rank_sum as V_aliasRankSum
import qualified SubstitutionStableHostShapes.Interface.Views.Host.Modules.Api.Alias_rank_product as V_aliasRankProduct
import qualified SubstitutionStableHostShapes.Interface.Views.Host.Modules.Api.Rank_sum as V_rankSum
import qualified SubstitutionStableHostShapes.Interface.Views.Host.Modules.Api.Rank_product as V_rankProduct
import qualified SubstitutionStableHostShapes.Interface.Views.Host.Modules.Api.Direct_sum as V_directSum
import qualified SubstitutionStableHostShapes.Interface.Views.Host.Modules.Api.Generic_sum as V_genericSum
import qualified SubstitutionStableHostShapes.Interface.Views.Host.Modules.Api.Direct_product as V_directProduct
import qualified SubstitutionStableHostShapes.Interface.Views.Host.Modules.Api.Generic_product as V_genericProduct
import SubstitutionStableHostShapes.Host.Modules.Api (Types(..))
import qualified SubstitutionStableHostShapes.Host.Modules.Api as H
import qualified SubstitutionStableHostShapes.Interface as I
import qualified SubstitutionStableHostShapes.Modules.Api as Api
import qualified SubstitutionStableHostShapes.Types.Modules.Api.Wrapped_poly_id as Wrapped

data HostTypes = HostTypes

instance H.Types HostTypes where
  type Box HostTypes = Maybe

genericProduct
  :: forall (a :: Type) (t :: Type)
   . (a, t)
  -> IO (V_genericProduct.Result HostTypes IO a t)
genericProduct (first, second) =
  pure (V_genericProduct.Result first second)

directProduct
  :: forall (a :: Type) (b :: Type) (c :: Type)
   . (a, (b, c))
  -> IO (V_directProduct.Result HostTypes IO a b c)
directProduct (first, (second, third)) =
  pure (V_directProduct.Result first second third)

genericSum
  :: forall (a :: Type) (t :: Type)
   . V_genericSum.Input HostTypes IO a t
  -> IO (V_genericSum.Result HostTypes IO a t)
genericSum = pure

directSum
  :: forall (a :: Type) (b :: Type) (c :: Type)
   . V_directSum.Input HostTypes IO a b c
  -> IO (V_directSum.Result HostTypes IO a b c)
directSum = pure

rankProduct
  :: (PolyId, ())
  -> IO (V_rankProduct.Result HostTypes IO)
rankProduct (identity, unit) =
  pure (V_rankProduct.Result identity unit)

rankSum
  :: V_rankSum.Input HostTypes IO
  -> IO (V_rankSum.Result HostTypes IO)
rankSum = pure

aliasRankProduct
  :: (PolyId, PolyId)
  -> IO (V_aliasRankProduct.Result HostTypes IO)
aliasRankProduct (first, second) =
  pure (V_aliasRankProduct.Result first second)

aliasRankSum
  :: V_aliasRankSum.Input HostTypes IO
  -> IO (V_aliasRankSum.Result HostTypes IO)
aliasRankSum = pure

newtypeRankProduct
  :: (PolyId, PolyId)
  -> IO (V_newtypeRankProduct.Result HostTypes IO)
newtypeRankProduct (first, second) =
  pure (V_newtypeRankProduct.Result first second)

newtypeRankSum
  :: V_newtypeRankSum.Input HostTypes IO
  -> IO (V_newtypeRankSum.Result HostTypes IO)
newtypeRankSum = pure

scopedApplication
  :: forall (f :: Type -> Type) (a :: Type) (b :: Type)
   . f (V_scopedApplication.Input'TypeArg1 HostTypes IO a b)
  -> IO (f (V_scopedApplication.Result'TypeArg1 HostTypes IO a b))
scopedApplication = pure

stagedHost :: forall a. a -> IO (forall b. IO (forall c. IO ((b, c) -> IO c)))
stagedHost _ = pure second
  where
    second :: forall b. IO (forall c. IO ((b, c) -> IO c))
    second = pure third
      where
        third :: forall c. IO ((b, c) -> IO c)
        third = pure $ \(_, value) -> pure value

instance H.Host HostTypes IO where
  pairSeed _ = pure Nothing
  choiceSeed _ = pure Nothing
  tie _ _ = pure
  genericProduct _ = Host.genericProduct
  directProduct _ = Host.directProduct
  genericSum _ = Host.genericSum
  directSum _ = Host.directSum
  rankProduct _ = Host.rankProduct
  rankSum _ = Host.rankSum
  aliasRankProduct _ = Host.aliasRankProduct
  aliasRankSum _ = Host.aliasRankSum
  newtypeRankProduct _ = Host.newtypeRankProduct
  newtypeRankSum _ = Host.newtypeRankSum
  scopedApplication _ = Host.scopedApplication
  stagedHost _ = Host.stagedHost

package :: P.Package HostTypes IO
package = P.create HostTypes

productSubstitution
  :: I.Product
       '[Int, I.Product '[Bool, Char]]
     :~: I.Product '[Int, Bool, Char]
productSubstitution = Refl

sumSubstitution
  :: I.Sum
       '[Int, I.Sum '[Bool, Char]]
     :~: I.Sum '[Int, Bool, Char]
sumSubstitution = Refl

type PolyId = forall a. IO (a -> IO a)

polyId :: PolyId
polyId = pure pure

publicRankRoundTrip :: IO Bool
publicRankRoundTrip = do
  wrapped <-
    Wrapped.mk
      package
      polyId
  projected <-
    Wrapped.get
      package
      wrapped
  identity <- projected @Bool
  identity True

aliasProductEquality
  :: V_aliasRankProduct.Result HostTypes IO
     :~: I.Product '[PolyId, PolyId]
aliasProductEquality = Refl

aliasSumEquality
  :: V_aliasRankSum.Input HostTypes IO
     :~: I.Sum '[PolyId, PolyId]
aliasSumEquality = Refl

newtypeProductEquality
  :: V_newtypeRankProduct.Result HostTypes IO
     :~: I.Product '[PolyId, PolyId]
newtypeProductEquality = Refl

newtypeSumEquality
  :: V_newtypeRankSum.Input HostTypes IO
     :~: I.Sum '[PolyId, PolyId]
newtypeSumEquality = Refl

directProductValue
  :: V_directProduct.Result HostTypes IO Int Bool Char
directProductValue = V_directProduct.Result 7 False 'x'

genericProductValue
  :: V_genericProduct.Result HostTypes IO Int (Bool, Char)
genericProductValue = directProductValue

productSelectors :: (Int, Bool, Char)
productSelectors = case directProductValue of
  V_directProduct.Result first second third ->
    (first, second, third)

directSumValue :: V_directSum.Input HostTypes IO Int Bool Char
directSumValue = V_directSum.Input'Third 'z'

genericSumValue
  :: V_genericSum.Input HostTypes IO Int (Either Bool Char)
genericSumValue = directSumValue

rankProductValue :: V_rankProduct.Result HostTypes IO
rankProductValue = V_rankProduct.Result polyId ()

rankProductResult :: IO (Bool, Char)
rankProductResult = case rankProductValue of
  V_rankProduct.Result apply () -> do
    boolId <- apply @Bool
    bool <- boolId False
    charId <- apply @Char
    char <- charId 'q'
    pure (bool, char)

rankSumValue :: V_rankSum.Input HostTypes IO
rankSumValue = V_rankSum.Input'First polyId

rankSumResult :: IO Bool
rankSumResult = case rankSumValue of
  V_rankSum.Input'First apply -> apply @Bool >>= \identity -> identity True
  V_rankSum.Input'Second () -> pure False

aliasRankProductValue :: V_aliasRankProduct.Result HostTypes IO
aliasRankProductValue = V_aliasRankProduct.Result polyId polyId

newtypeRankProductValue :: V_newtypeRankProduct.Result HostTypes IO
newtypeRankProductValue = V_newtypeRankProduct.Result polyId polyId

aliasRankResults :: IO (Bool, Char)
aliasRankResults = case aliasRankProductValue of
  V_aliasRankProduct.Result aliasId expandedId -> do
    boolId <- aliasId @Bool
    bool <- boolId False
    charId <- expandedId @Char
    char <- charId 'a'
    pure (bool, char)

newtypeRankResults :: IO (Bool, Char)
newtypeRankResults = case newtypeRankProductValue of
  V_newtypeRankProduct.Result newtypeId expandedId -> do
    boolId <- newtypeId @Bool
    bool <- boolId True
    charId <- expandedId @Char
    char <- charId 'b'
    pure (bool, char)

main :: IO ()
main = do
  _ <-
    Api.runStagedCalls
      package
  _ <- pure productSubstitution
  _ <- pure sumSubstitution
  _ <- pure aliasProductEquality
  _ <- pure aliasSumEquality
  _ <- pure newtypeProductEquality
  _ <- pure newtypeSumEquality
  _ <- genericProduct (7 :: Int, (False, 'x'))
  _ <- directProduct (7 :: Int, (False, 'x'))
  _ <- genericSum genericSumValue
  if productSelectors == (7, False, 'x')
    then pure ()
    else error "flat product selectors changed"
  rankResult <- rankProductResult
  if rankResult == (False, 'q')
    then pure ()
    else error "rank-N product pattern changed"
  choice <- rankSumResult
  if choice
    then pure ()
    else error "rank-N sum pattern changed"
  aliases <- aliasRankResults
  newtypes <- newtypeRankResults
  if aliases == (False, 'a') && newtypes == (True, 'b')
    then pure ()
    else error "rank-N alias/newtype equality changed"
  publicRank <- publicRankRoundTrip
  if publicRank
    then pure ()
    else error "rank-N public input/export staging changed"
