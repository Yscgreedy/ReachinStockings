#include "ReachinMaterialAssets.h"

#include "AssetRegistry/AssetRegistryModule.h"
#include "AssetRegistry/IAssetRegistry.h"
#include "AssetRegistry/AssetData.h"
#include "Modules/ModuleManager.h"
#include "Engine/Texture2D.h"
#include "Materials/Material.h"
#include "Materials/MaterialFunction.h"
#include "Materials/MaterialInstanceConstant.h"
#include "Misc/App.h"
#include "Misc/PackageName.h"
#include "Misc/Paths.h"
#include "Misc/SecureHash.h"
#include "RenderUtils.h"
#include "RenderingThread.h"
#include "TextureCompiler.h"
#include "UObject/MetaData.h"
#include "UObject/Package.h"
#include "UObject/UObjectGlobals.h"

namespace Reachin
{
namespace
{
constexpr const TCHAR* OwnerKey = TEXT("ReachinStockings.MaterialOwner.V1");
constexpr const TCHAR* DigestKey = TEXT("ReachinStockings.MaterialDigest.V1");
constexpr const TCHAR* RoleKey = TEXT("ReachinStockings.MaterialRole.V1");

FString Metadata(const UObject* O, const TCHAR* Key)
{
    return O ? FString(O->GetOutermost()->GetMetaData().GetValue(O, Key)) : FString();
}

FString BundlePrefix(const FString& Owner)
{
    return FPackageName::GetLongPackagePath(Owner) / (FPackageName::GetLongPackageAssetName(Owner) + TEXT("_Materials"));
}

FString BundleDigest(const FNativeMaterialPayload& P)
{
    // 32 four-byte ABI scalar fields (including arrays); fixed Win64 layout, no padding.
    static_assert(sizeof(ReachinOpenPbrSurface) == 128);
    FSHA1 Hash;
    constexpr ANSICHAR Version[] = "ReachinUE69NativeGraphV1";
    Hash.Update(reinterpret_cast<const uint8*>(Version), sizeof(Version));
    Hash.Update(reinterpret_cast<const uint8*>(&P.Surface), sizeof(P.Surface));
    const uint8 Context[]{ uint8(P.bHasTangents), uint8(Substrate::IsSubstrateEnabled()) };
    Hash.Update(Context, sizeof(Context));
    for (const TOptional<FNativeImage>* Value : {&P.BaseColor, &P.Normal, &P.ORM, &P.Optics})
    {
        const uint8 Present = uint8(Value->IsSet());
        Hash.Update(&Present, sizeof(Present));
        if (!Value->IsSet()) continue;
        const auto& I = Value->GetValue();
        const uint32 Shape[]{uint32(I.Width), uint32(I.Height), uint32(I.bSRGB), uint32(I.BGRA.Num())};
        Hash.Update(reinterpret_cast<const uint8*>(Shape), sizeof(Shape));
        Hash.Update(I.BGRA.GetData(), I.BGRA.Num());
    }
    if (P.MicroNormal)
    {
        constexpr ANSICHAR LayeredVersion[]="ReachinUE98LayeredNormalsV2";
        Hash.Update(reinterpret_cast<const uint8*>(LayeredVersion),sizeof(LayeredVersion));
        const auto& I=P.MicroNormal.GetValue();
        const uint32 Shape[]{uint32(I.Width),uint32(I.Height),uint32(I.bSRGB),uint32(I.BGRA.Num())};
        const float Tile[]{P.MicroTileScale.X,P.MicroTileScale.Y};
        Hash.Update(reinterpret_cast<const uint8*>(Shape),sizeof(Shape));
        Hash.Update(reinterpret_cast<const uint8*>(Tile),sizeof(Tile));
        Hash.Update(I.BGRA.GetData(),I.BGRA.Num());
    }
    if (P.KnitAxis)
    {
        constexpr ANSICHAR KnitVersion[]="ReachinUE98KnitAxisV1";
        Hash.Update(reinterpret_cast<const uint8*>(KnitVersion),sizeof(KnitVersion));
        const auto& I=P.KnitAxis.GetValue();
        const uint32 Shape[]{uint32(I.Width),uint32(I.Height),uint32(I.bSRGB),uint32(I.BGRA.Num())};
        Hash.Update(reinterpret_cast<const uint8*>(Shape),sizeof(Shape));
        Hash.Update(I.BGRA.GetData(),I.BGRA.Num());
    }
    Hash.Final();
    uint8 Bytes[20];
    Hash.GetHash(Bytes);
    return BytesToHex(Bytes, UE_ARRAY_COUNT(Bytes)).ToLower();
}

bool IsOwned(const UObject* O, const FString& Owner, const FString& Digest, const TCHAR* Role)
{
    if (!O || O->GetName() != Role) return false;
    const FString Package = O->GetOutermost()->GetName();
    return Package.StartsWith(BundlePrefix(Owner) + TEXT("/"))
        && FPackageName::GetLongPackageAssetName(Package) == Role
        && Metadata(O, OwnerKey) == Owner && Metadata(O, RoleKey) == Role
        && Metadata(O, DigestKey) == Digest;
}

struct FItem
{
    const TCHAR* Name;
    UClass* Type;
    bool bNeeded;
};

TArray<FItem> Items(const FNativeMaterialPayload& P)
{
    return {
        {TEXT("TF_BaseColor"), UTexture2D::StaticClass(), P.BaseColor.IsSet()},
        {TEXT("TF_Normal"), UTexture2D::StaticClass(), P.Normal.IsSet()},
        {TEXT("TF_ORM"), UTexture2D::StaticClass(), P.ORM.IsSet()},
        {TEXT("TF_OpticsV1"), UTexture2D::StaticClass(), P.Optics.IsSet()},
        {TEXT("MF_OpticsV1"), UMaterialFunction::StaticClass(), P.Optics.IsSet()},
        {TEXT("M_Stocking"), UMaterial::StaticClass(), true},
        {TEXT("MI_Stocking"), UMaterialInstanceConstant::StaticClass(), true},
        {TEXT("TF_MicroNormal"), UTexture2D::StaticClass(), P.MicroNormal.IsSet()},
        {TEXT("MF_LayeredNormals"), UMaterialFunction::StaticClass(), P.MicroNormal.IsSet()},
        {TEXT("TF_KnitAxis"), UTexture2D::StaticClass(), P.KnitAxis.IsSet()}
    };
}

FNativeMaterialStage ToStage(const TArray<UObject*>& O)
{
    check(O.Num() == 10);
    FNativeMaterialStage Stage{ Cast<UMaterialFunction>(O[4]), Cast<UMaterial>(O[5]),
        Cast<UMaterialInstanceConstant>(O[6]), Cast<UTexture2D>(O[0]),
        Cast<UTexture2D>(O[1]), Cast<UTexture2D>(O[2]), Cast<UTexture2D>(O[3]) };
    Stage.MicroNormal=Cast<UTexture2D>(O[7]);
    Stage.LayeredNormalsFunction=Cast<UMaterialFunction>(O[8]);
    Stage.KnitAxis=Cast<UTexture2D>(O[9]);
    return Stage;
}

UObject* FindExisting(const FString& PackageName, const FItem& Item)
{
    UPackage* Package = FindPackage(nullptr, *PackageName);
    if (FPackageName::DoesPackageExist(PackageName))
        Package = LoadPackage(nullptr, *PackageName, LOAD_None);
    return Package ? FindObject<UObject>(Package, Item.Name) : nullptr;
}

bool ValidBundle(const FString& Root, const FString& Owner, const FString& Digest,
    const TArray<FItem>& Layout, FNativeMaterialStage& Stage, TArray<TStrongObjectPtr<UObject>>& Held)
{
    TArray<UObject*> Objects;
    for (const FItem& Item : Layout)
    {
        UObject* O = nullptr;
        if (Item.bNeeded)
        {
            O = FindExisting(Root / Item.Name, Item);
            if (!O || !O->IsA(Item.Type) || !IsOwned(O, Owner, Digest, Item.Name))
                return false;
        }
        Objects.Add(O);
    }
    FNativeMaterialStage Candidate = ToStage(Objects);
    if (Candidate.Instance->Parent != Candidate.Master)
        return false;
    for (UObject* O : Objects)
        if (O) Held.Emplace(O);
    Stage = Candidate;
    return true;
}

bool VacantBundle(const FString& Root, const TArray<FItem>& Layout)
{
    for (const FItem& Item : Layout)
    {
        const FString PackageName = Root / Item.Name;
        if (Item.bNeeded && (!FPackageName::IsValidLongPackageName(PackageName)
            || FindPackage(nullptr, *PackageName) || FPackageName::DoesPackageExist(PackageName)))
            return false;
    }
    return true;
}

void ReadReceipt(UMaterialInstanceConstant* Instance, const FNativeMaterialPayload& Payload, FNativeMaterialReceipt& R)
{
    R.Shading = Metadata(Instance, TEXT("ReachinStockings.MaterialShading.V1"));
    R.Opacity = Metadata(Instance, TEXT("ReachinStockings.MaterialOpacity.V1"));
    R.Normal = Metadata(Instance, TEXT("ReachinStockings.MaterialNormal.V1"));
    Metadata(Instance, TEXT("ReachinStockings.MaterialLimitations.V1")).ParseIntoArrayLines(R.Limitations);
    R.bReused = true;
    for (const FString& Warning : Payload.Warnings) R.Limitations.AddUnique(Warning);
    R.Limitations.Add(TEXT("Original generation receipt only; reused assets were not recompiled or revalidated. Intentional UE edits, if any, are retained."));
}
}

#if WITH_DEV_AUTOMATION_TESTS
FString FNativeMaterialAssets::BundleRootForTest(const FString& MeshPackage, const FNativeMaterialPayload& Payload)
{
    return BundlePrefix(MeshPackage) / BundleDigest(Payload);
}
#endif

bool FNativeMaterialAssets::AllowsReplacement(const FString& MeshPackage,
    UMaterialInterface* Current, FString& Error)
{
    if (!Current || Current == UMaterial::GetDefaultMaterial(MD_Surface))
        return true;

    const auto* Instance = Cast<UMaterialInstanceConstant>(Current);
    const FString Key = Metadata(Instance, DigestKey);
    if (!Key.IsEmpty() && IsOwned(Instance, MeshPackage, Key, TEXT("MI_Stocking"))
        && IsOwned(Instance->Parent, MeshPackage, Key, TEXT("M_Stocking"))
        && FPackageName::GetLongPackagePath(Instance->GetOutermost()->GetName())
         == FPackageName::GetLongPackagePath(Instance->Parent->GetOutermost()->GetName()))
        return true;

    Error = TEXT("The stocking material slot uses a user or unrelated material. No asset was modified. Use geometry-only generation, or explicitly assign the default material before opting in.");
    return false;
}

bool FNativeMaterialAssets::Prepare(const FString& MeshPackage, const FNativeMaterialPayload& Payload,
    UMaterialInterface* Current, FString& Error)
{
    if (!IsInGameThread() || !FApp::CanEverRender() || !AllowsReplacement(MeshPackage, Current, Error))
    {
        if (Error.IsEmpty()) Error = TEXT("Native material generation requires the rendering-enabled editor game thread.");
        return false;
    }
    Owner = MeshPackage;
    Digest = BundleDigest(Payload);
    const auto Layout = Items(Payload);
    FString Root = BundlePrefix(Owner) / Digest;

    // Retain matching bundles, including deliberate edits made in UE.
    const auto* Existing = Cast<UMaterialInstanceConstant>(Current);
    if (Existing && Metadata(Existing, DigestKey) == Digest
        && ValidBundle(FPackageName::GetLongPackagePath(Existing->GetOutermost()->GetName()),
            Owner, Digest, Layout, Stage, ReusedAssets) && Stage.Instance == Existing)
    {
        ReadReceipt(Stage.Instance, Payload, Receipt);
        return true;
    }
    ReusedAssets.Reset();
    Stage = {};
    if (ValidBundle(Root, Owner, Digest, Layout, Stage, ReusedAssets))
    {
        ReadReceipt(Stage.Instance, Payload, Receipt);
        return true;
    }

    // Collisions may have produced an alternate version folder. Deduplicate those as
    // well, but only exact owned instances under this mesh's generated namespace.
    auto& Registry = FModuleManager::LoadModuleChecked<FAssetRegistryModule>(TEXT("AssetRegistry")).Get();
    FString DiskPrefix;
    if (FPackageName::TryConvertLongPackageNameToFilename(BundlePrefix(Owner), DiskPrefix)
        && FPaths::DirectoryExists(DiskPrefix))
        Registry.ScanPathsSynchronous({BundlePrefix(Owner)});
    TArray<FAssetData> ExistingAssets;
    Registry.GetAssetsByPath(FName(*BundlePrefix(Owner)), ExistingAssets, true);
    TArray<FString> AlternateRoots;
    for (const FAssetData& Asset : ExistingAssets)
    {
        const FString Path = FPackageName::GetLongPackagePath(Asset.PackageName.ToString());
        if (Asset.AssetName == TEXT("MI_Stocking") && Path.StartsWith(Root + TEXT("_")))
            AlternateRoots.AddUnique(Path);
    }
    AlternateRoots.Sort();
    for (const FString& Other : AlternateRoots)
    {
        if (ValidBundle(Other, Owner, Digest, Layout, Stage, ReusedAssets))
        {
            ReadReceipt(Stage.Instance, Payload, Receipt);
            return true;
        }
    }

    // A partially saved or foreign package is never overwritten. Use a distinct
    // versioned folder on collision; identical attached bundles remain reusable.
    if (!VacantBundle(Root, Layout))
    {
        Root += TEXT("_") + FGuid::NewGuid().ToString(EGuidFormats::Digits);
        if (!VacantBundle(Root, Layout))
        {
            Error = TEXT("Could not reserve an independent native material bundle.");
            return false;
        }
    }

    TArray<UObject*> Objects;
    for (const FItem& Item : Layout)
    {
        UObject* Object = nullptr;
        if (Item.bNeeded)
        {
            UPackage* Package = CreatePackage(*(Root / Item.Name));
            if (!Package)
            {
                Error = TEXT("Could not allocate a native material package.");
                return false;
            }
            // Source bulk and material subobjects must never cross package boundaries.
            Object = NewObject<UObject>(Package, Item.Type, FName(Item.Name), RF_Transactional);
            if (!Object)
            {
                Error = TEXT("Could not allocate a native material asset.");
                return false;
            }
            NewAssets.Emplace(Object);
        }
        Objects.Add(Object);
    }
    Stage = ToStage(Objects);
    Stage.bAllowUnregisteredPackages = true;
    return BuildNativeMaterialStage(Payload, Stage, Receipt, Error);
}

void FNativeMaterialAssets::Publish()
{
    check(IsInGameThread() && Stage.Instance && !bPublished);
    for (const TStrongObjectPtr<UObject>& Held : NewAssets)
    {
        UObject* O = Held.Get();
        auto& Data = O->GetOutermost()->GetMetaData();
        Data.SetValue(O, OwnerKey, *Owner);
        Data.SetValue(O, DigestKey, *Digest);
        Data.SetValue(O, RoleKey, *O->GetName());
        if (O == Stage.Instance)
        {
            Data.SetValue(O, TEXT("ReachinStockings.MaterialShading.V1"), *Receipt.Shading);
            Data.SetValue(O, TEXT("ReachinStockings.MaterialOpacity.V1"), *Receipt.Opacity);
            Data.SetValue(O, TEXT("ReachinStockings.MaterialNormal.V1"), *Receipt.Normal);
            Data.SetValue(O, TEXT("ReachinStockings.MaterialLimitations.V1"), *FString::Join(Receipt.Limitations, TEXT("\n")));
        }
        O->SetFlags(RF_Public | RF_Standalone);
    }
    // Publish only after every dependency is public.
    for (const TStrongObjectPtr<UObject>& Held : NewAssets)
    {
        FAssetRegistryModule::AssetCreated(Held.Get());
        Held->MarkPackageDirty();
    }
    bPublished = true;
}

FNativeMaterialAssets::~FNativeMaterialAssets()
{
    if (bPublished || NewAssets.IsEmpty()) return;
    TArray<UTexture*> Pending;
    for (const TStrongObjectPtr<UObject>& Held : NewAssets)
        if (UTexture2D* Texture = Cast<UTexture2D>(Held.Get()); Texture && Texture->Source.IsValid())
            Pending.Add(Texture);
    FTextureCompilingManager::Get().FinishCompilation(Pending);
    FlushRenderingCommands();
    for (const TStrongObjectPtr<UObject>& Held : NewAssets)
    {
        UObject* O = Held.Get();
        O->ClearFlags(RF_Public | RF_Standalone);
        O->GetOutermost()->SetDirtyFlag(false);
        O->MarkAsGarbage();
    }
}
}
