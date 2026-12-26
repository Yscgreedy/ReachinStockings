#include "ReachinMaterialAssets.h"
#include "ReachinStaticMesh.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "AssetRegistry/AssetRegistryModule.h"
#include "AssetRegistry/IAssetRegistry.h"
#include "AssetRegistry/AssetData.h"
#include "Dom/JsonObject.h"
#include "Editor.h"
#include "Engine/StaticMesh.h"
#include "Engine/Texture2D.h"
#include "HAL/FileManager.h"
#include "Materials/Material.h"
#include "Materials/MaterialExpressionMaterialFunctionCall.h"
#include "Materials/MaterialExpressionTextureSampleParameter2D.h"
#include "Materials/MaterialFunction.h"
#include "Materials/MaterialInstanceConstant.h"
#include "Misc/AutomationTest.h"
#include "Misc/PackageName.h"
#include "Misc/Paths.h"
#include "Modules/ModuleManager.h"
#include "Serialization/JsonReader.h"
#include "Serialization/JsonSerializer.h"
#include "Serialization/JsonWriter.h"
#include "StaticMeshOperations.h"
#include "UObject/MetaData.h"
#include "UObject/Package.h"
#include "UObject/SavePackage.h"

namespace Reachin
{
bool CheckSelectedWithNativeMaterial(FAutomationTestBase& Test, const FString& Fixture);
}
namespace
{
using namespace Reachin;
constexpr const TCHAR* MeshPackage = TEXT("/Game/ReachinMaterialQA/Frozen");
constexpr const TCHAR* MeshPath = TEXT("/Game/ReachinMaterialQA/Frozen.Frozen");
constexpr const TCHAR* BundlePath = TEXT("/Game/ReachinMaterialQA/Frozen_Materials");

int32 RegisteredAssets()
{
    auto& Registry = FModuleManager::LoadModuleChecked<FAssetRegistryModule>(TEXT("AssetRegistry")).Get();
    TArray<FAssetData> Assets;
    Registry.GetAssetsByPath(FName(BundlePath), Assets, true);
    return Assets.Num();
}

bool Capture(FAutomationTestBase& Test, const FString& Recipe, FCoreMesh& Core)
{
    FString Error;
    if (!GenerateCoreMesh(Recipe, {}, {}, false, Core, Error, true) || !Core.Material)
    {
        Test.AddError(TEXT("Core reference payload: ") + Error);
        return false;
    }
    return true;
}

bool Recipes(FAutomationTestBase& Test, FString& Original, FString& Changed, FString& Failed)
{
    FString Error;
    if (!ReadRecipe(PluginRelativePath(TEXT("Resources/black.rsk.json")), Original, Error))
    {
        Test.AddError(Error);
        return false;
    }
    Changed = Original;
    Failed = Original;
    if (Changed.ReplaceInline(TEXT("\"oiliness\": 0.25"), TEXT("\"oiliness\": 0.75"), ESearchCase::CaseSensitive) != 1
        || Failed.ReplaceInline(TEXT("\"oiliness\": 0.25"), TEXT("\"oiliness\": 0.50"), ESearchCase::CaseSensitive) != 1)
    {
        Test.AddError(TEXT("Frozen oiliness fixture changed."));
        return false;
    }
    auto ChangeCut = [](FString& Recipe, double End)
    {
        TSharedPtr<FJsonObject> Json;
        if (!FJsonSerializer::Deserialize(TJsonReaderFactory<>::Create(Recipe), Json)) return false;
        Json->GetObjectField(TEXT("silhouette"))->SetNumberField(TEXT("s_end"), End);
        Recipe.Reset();
        return FJsonSerializer::Serialize(Json.ToSharedRef(), TJsonWriterFactory<>::Create(&Recipe));
    };
    return ChangeCut(Changed, 0.61) && ChangeCut(Failed, 0.55);
}

bool CheckBundle(FAutomationTestBase& Test, UMaterialInstanceConstant* MIC,
    const FNativeMaterialPayload& P, TArray<UObject*>& Assets)
{
    if (!Test.TestNotNull(TEXT("Native MIC assigned"), MIC))
        return false;
    UMaterial* Master = Cast<UMaterial>(MIC->Parent);
    if (!Test.TestNotNull(TEXT("Native editable material parent"), Master))
        return false;
    const FString Root = FPackageName::GetLongPackagePath(MIC->GetOutermost()->GetName());
    auto CheckAsset = [&](UObject* O)
    {
        if (!O) return false;
        auto& Meta = O->GetOutermost()->GetMetaData();
        return Test.TestTrue(TEXT("Direct public package, persisted generated ownership"),
            O->GetOuter() == O->GetOutermost() && O->HasAllFlags(RF_Public | RF_Standalone)
            && !O->HasAnyFlags(RF_Transient)
            && FPackageName::GetLongPackagePath(O->GetOutermost()->GetName()) == Root
            && FString(Meta.GetValue(O, TEXT("ReachinStockings.MaterialOwner.V1"))) == MeshPackage
            && !FString(Meta.GetValue(O, TEXT("ReachinStockings.MaterialDigest.V1"))).IsEmpty());
    };
    bool bOK = CheckAsset(MIC) && CheckAsset(Master);
    bOK &= Test.TestTrue(TEXT("Native material retained translucent, two-sided graph"),
        Master->TwoSided && Master->GetBlendMode() == BLEND_Translucent);

    struct FMap
    {
        const TCHAR* Parameter;
        const TOptional<FNativeImage>* Data;
    };
    const FMap Maps[]{
        {TEXT("Reachin_BaseColor"), &P.BaseColor}, {TEXT("Reachin_Normal"), &P.Normal},
        {TEXT("Reachin_ORM"), &P.ORM}, {TEXT("Reachin_OpticsV1"), &P.Optics}
    };
    for (const FMap& Map : Maps)
    {
        int32 Count = 0;
        UTexture2D* Texture = nullptr;
        for (UMaterialExpression* Node : Master->GetExpressionCollection().Expressions)
        {
            if (auto* Param = Cast<UMaterialExpressionTextureSampleParameter2D>(Node);
                Param && Param->ParameterName == Map.Parameter)
            {
                ++Count;
                Texture = Cast<UTexture2D>(Param->Texture);
            }
        }
        if (!Map.Data->IsSet())
        {
            bOK &= Test.TestEqual(TEXT("Absent image has no texture parameter"), Count, 0);
            continue;
        }
        if (!Test.TestTrue(TEXT("Native graph has exactly one resolved texture parameter"), Count == 1 && Texture))
            return false;
        Assets.Add(Texture);
        bOK &= CheckAsset(Texture);
        UTexture* InstanceValue = nullptr;
        bOK &= Test.TestTrue(TEXT("MIC resolves the same texture parameter"),
            MIC->GetTextureParameterValue(FHashedMaterialParameterInfo(FName(Map.Parameter)), InstanceValue)
            && InstanceValue == Texture);
        const FNativeImage& Image = Map.Data->GetValue();
        TArray64<uint8> Bytes;
        bOK &= Test.TestTrue(TEXT("Native source bytes survive package save/reload"),
            Texture->Source.GetMipData(Bytes, 0) && Bytes.Num() == Image.BGRA.Num()
            && FMemory::Memcmp(Bytes.GetData(), Image.BGRA.GetData(), Image.BGRA.Num()) == 0);
        bOK &= Test.TestTrue(TEXT("Native source dimensions and transfer/channel flags"),
            Texture->Source.GetSizeX() == Image.Width && Texture->Source.GetSizeY() == Image.Height
            && Texture->Source.GetFormat() == TSF_BGRA8 && Texture->SRGB == Image.bSRGB
            && Texture->AddressX == TA_Wrap && Texture->AddressY == TA_Clamp
            && Texture->CompressionNone && !Texture->CompressionNoAlpha && !Texture->bFlipGreenChannel
            && Texture->MipGenSettings == TMGS_NoMipmaps);
    }
    int32 Calls = 0;
    UMaterialFunction* Optics = nullptr;
    for (UMaterialExpression* Node : Master->GetExpressionCollection().Expressions)
    {
        if (auto* Call = Cast<UMaterialExpressionMaterialFunctionCall>(Node))
        {
            ++Calls;
            Optics = Cast<UMaterialFunction>(Call->MaterialFunction);
        }
    }
    bOK &= Test.TestEqual(TEXT("Persisted optics function call count"), Calls, P.Optics ? 1 : 0);
    if (P.Optics)
    {
        bOK &= Test.TestTrue(TEXT("Native optics function persists with expressions"),
            Optics && !Optics->GetExpressionCollection().Expressions.IsEmpty());
        bOK &= CheckAsset(Optics);
        if (Optics) Assets.Add(Optics);
    }
    Assets.Add(Master);
    Assets.Add(MIC);
    return bOK;
}

bool SaveAsset(FAutomationTestBase& Test, UObject* Asset)
{
    FSavePackageArgs Args;
    Args.TopLevelFlags = RF_Public | RF_Standalone;
    const FString File = FPackageName::LongPackageNameToFilename(Asset->GetOutermost()->GetName(),
        FPackageName::GetAssetPackageExtension());
    if (!IFileManager::Get().MakeDirectory(*FPaths::GetPath(File), true)
        || !UPackage::SavePackage(Asset->GetOutermost(), Asset, *File, Args))
    {
        Test.AddError(TEXT("Could not save QA asset: ") + Asset->GetName());
        return false;
    }
    Asset->GetOutermost()->SetDirtyFlag(false);
    return true;
}

bool Generate(FAutomationTestBase& Test, const FGenerateInput& Input, UStaticMesh*& Mesh,
    FNativeMaterialReceipt& Receipt)
{
    FString Error;
    if (!GenerateAsset(Input, Mesh, Error, &Receipt))
    {
        Test.AddError(Error);
        return false;
    }
    return true;
}

bool RenderValid(UStaticMesh* Mesh)
{
    return Mesh && Mesh->HasValidRenderData(true, 0) && Mesh->GetMeshDescription(0);
}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FReachinMaterialAssetGenerate, "ReachinStockings.MaterialAssets.Generate",
    EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FReachinMaterialAssetGenerate::RunTest(const FString&)
{
    FString Original, Changed, Failed;
    if (!Recipes(*this, Original, Changed, Failed)
        || !TestFalse(TEXT("Only run in disposable new QA project"), FPackageName::DoesPackageExist(MeshPackage)))
        return false;
    FCoreMesh CoreA, CoreB, CoreFailed;
    if (!Capture(*this, Original, CoreA) || !Capture(*this, Changed, CoreB)
        || !Capture(*this, Failed, CoreFailed)) return false;
    FGenerateInput Input;
    Input.DestinationPackage = MeshPackage;
    Input.Recipe = Original;
    UStaticMesh* Mesh = nullptr;
    FNativeMaterialReceipt Receipt;
    if (!Generate(*this, Input, Mesh, Receipt)
        || !TestTrue(TEXT("Geometry-only default has no native material assets"),
            RenderValid(Mesh) && Mesh->GetMaterial(0) == UMaterial::GetDefaultMaterial(MD_Surface)
            && RegisteredAssets() == 0)) return false;
    const auto HashA = FStaticMeshOperations::ComputeSHAHash(*Mesh->GetMeshDescription(0));
    auto* UserMaterial = LoadObject<UMaterialInterface>(nullptr,
        TEXT("/Engine/EngineMaterials/EmissiveMeshMaterial.EmissiveMeshMaterial"));
    if (!TestNotNull(TEXT("Unrelated material control"), UserMaterial)) return false;
    Mesh->SetMaterial(0, UserMaterial);
    const bool WasDirty = Mesh->GetPackage()->IsDirty();
    Input.bGenerateNativeMaterial = true;
    FString Error;
    UStaticMesh* Result = nullptr;
    if (!TestTrue(TEXT("Native opt-in protects user stocking material and mesh"),
        !GenerateAsset(Input, Result, Error) && !Result && Error.Contains(TEXT("user or unrelated"))
        && Mesh->GetMaterial(0) == UserMaterial && Mesh->GetPackage()->IsDirty() == WasDirty
        && RegisteredAssets() == 0)) return false;
    auto Slots = Mesh->GetStaticMaterials();
    const auto OriginalSlots = Slots;
    Slots[0].ImportedMaterialSlotName = FName(TEXT("RenamedByUser"));
    Mesh->SetStaticMaterials(Slots);
    if (!TestTrue(TEXT("Missing imported stocking slot is rejected without adopting another slot"),
        !GenerateAsset(Input, Result, Error) && !Result && Error.Contains(TEXT("slot is missing"))
        && Mesh->GetMaterial(0) == UserMaterial && RegisteredAssets() == 0)) return false;
    Slots = OriginalSlots;
    Slots.Add(OriginalSlots[0]);
    Mesh->SetStaticMaterials(Slots);
    if (!TestTrue(TEXT("Duplicate imported stocking slots are rejected"),
        !GenerateAsset(Input, Result, Error) && !Result && Error.Contains(TEXT("ambiguous"))
        && Mesh->GetMaterial(0) == UserMaterial && RegisteredAssets() == 0)) return false;
    Mesh->SetStaticMaterials(OriginalSlots);
    Mesh->SetMaterial(0, UMaterial::GetDefaultMaterial(MD_Surface));
    auto Mats = Mesh->GetStaticMaterials();
    const FName CustomSlot(TEXT("UserSlot"));
    Mats.Emplace(UserMaterial, CustomSlot, CustomSlot);
    Mesh->SetStaticMaterials(Mats);

    if (!Generate(*this, Input, Result, Receipt)) return false;
    UMaterialInstanceConstant* A = Cast<UMaterialInstanceConstant>(Mesh->GetMaterial(0));
    TArray<UObject*> AssetsA;
    if (!TestTrue(TEXT("First opt-in attaches native material without changing geometry or extra slot"),
        Result == Mesh && RenderValid(Mesh) && !Receipt.bReused && !Receipt.Limitations.IsEmpty()
        && Mesh->GetMaterial(1) == UserMaterial && RegisteredAssets() == 7
        && FStaticMeshOperations::ComputeSHAHash(*Mesh->GetMeshDescription(0)) == HashA)
        || !CheckBundle(*this, A, CoreA.Material.GetValue(), AssetsA)) return false;

    if (!Generate(*this, Input, Result, Receipt)
        || !TestTrue(TEXT("Identical opt-in reuses same seven packages"),
            Mesh->GetMaterial(0) == A && Receipt.bReused && RegisteredAssets() == 7)) return false;

    Input.bGenerateNativeMaterial = false;
    if (!Generate(*this, Input, Result, Receipt)
        || !TestTrue(TEXT("Geometry-only repeat retains native and extra user slots"),
            Mesh->GetMaterial(0) == A && Mesh->GetMaterial(1) == UserMaterial && RegisteredAssets() == 7)) return false;
    Input.bGenerateNativeMaterial = true;

    // An unrelated asset at the deterministic B texture path must survive unchanged.
    const FString Occupied = FNativeMaterialAssets::BundleRootForTest(MeshPackage, CoreB.Material.GetValue()) / TEXT("TF_BaseColor");
    UPackage* ForeignPackage = CreatePackage(*Occupied);
    UMaterial* Foreign = NewObject<UMaterial>(ForeignPackage, TEXT("TF_BaseColor"), RF_Public | RF_Standalone);
    FAssetRegistryModule::AssetCreated(Foreign);
    Foreign->MarkPackageDirty();
    const int32 BaseCount = RegisteredAssets();

    Input.Recipe = Failed;
    Input.bFailAfterRebuildForTest = true;
    const bool BeforeFailedDirty = Mesh->GetPackage()->IsDirty();
    if (!TestTrue(TEXT("Injected post-rebuild failure publishes no material assets and restores mesh"),
        !GenerateAsset(Input, Result, Error) && !Result && Error.Contains(TEXT("restored"))
        && Mesh->GetMaterial(0) == A && Mesh->GetMaterial(1) == UserMaterial
        && Mesh->GetPackage()->IsDirty() == BeforeFailedDirty && RenderValid(Mesh)
        && RegisteredAssets() == BaseCount
        && FStaticMeshOperations::ComputeSHAHash(*Mesh->GetMeshDescription(0)) == HashA)) return false;
    const FString FailedRoot = FNativeMaterialAssets::BundleRootForTest(MeshPackage, CoreFailed.Material.GetValue());
    for (const TCHAR* Name : {TEXT("TF_BaseColor"), TEXT("TF_Normal"), TEXT("TF_ORM"), TEXT("TF_OpticsV1"),
        TEXT("MF_OpticsV1"), TEXT("M_Stocking"), TEXT("MI_Stocking")})
    {
        UPackage* Package = FindPackage(nullptr, *(FailedRoot / Name));
        if (!TestTrue(TEXT("Failed staged package is not dirty"), !Package || !Package->IsDirty())) return false;
    }

    Input.bFailAfterRebuildForTest = false;
    Input.Recipe = Changed;
    if (!Generate(*this, Input, Result, Receipt)) return false;
    UMaterialInstanceConstant* B = Cast<UMaterialInstanceConstant>(Mesh->GetMaterial(0));
    TArray<UObject*> AssetsB;
    const auto HashB = FStaticMeshOperations::ComputeSHAHash(*Mesh->GetMeshDescription(0));
    if (!TestTrue(TEXT("Changed recipe uses independent bundle; collision untouched"),
        Result == Mesh && B && A != B && HashB != HashA && RenderValid(Mesh)
        && Mesh->GetMaterial(1) == UserMaterial && RegisteredAssets() == BaseCount + 7
        && FindObject<UMaterial>(ForeignPackage, TEXT("TF_BaseColor")) == Foreign
        && ForeignPackage->IsDirty())
        || !CheckBundle(*this, B, CoreB.Material.GetValue(), AssetsB)
        || !TestTrue(TEXT("Undo restores prior material and matching source/render mesh"),
            GEditor && GEditor->UndoTransaction() && Mesh->GetMaterial(0) == A
            && Mesh->GetMaterial(1) == UserMaterial && RenderValid(Mesh)
            && FStaticMeshOperations::ComputeSHAHash(*Mesh->GetMeshDescription(0)) == HashA)
        || !TestTrue(TEXT("Redo restores changed bundle and matching mesh"),
            GEditor->RedoTransaction() && Mesh->GetMaterial(0) == B && Mesh->GetMaterial(1) == UserMaterial
            && RenderValid(Mesh) && FStaticMeshOperations::ComputeSHAHash(*Mesh->GetMeshDescription(0)) == HashB))
        return false;

    Input.Recipe = Original;
    if (!Generate(*this, Input, Result, Receipt)
        || !TestTrue(TEXT("A/B/A reuses earlier owned bundle"), Receipt.bReused && Mesh->GetMaterial(0) == A
            && RegisteredAssets() == BaseCount + 7)) return false;
    Input.Recipe = Changed;
    if (!Generate(*this, Input, Result, Receipt)
        || !TestTrue(TEXT("Alternate collision bundle also deduplicates"),
            Receipt.bReused && Mesh->GetMaterial(0) == B && RegisteredAssets() == BaseCount + 7)) return false;
    Input.Recipe = Original;
    if (!Generate(*this, Input, Result, Receipt) || Mesh->GetMaterial(0) != A) return false;

    // Persist only the two explicitly generated sets, their mesh and this controlled
    // foreign fixture. No Save All or mutation of external assets.
    for (UObject* Asset : AssetsA) if (!SaveAsset(*this, Asset)) return false;
    for (UObject* Asset : AssetsB) if (!SaveAsset(*this, Asset)) return false;
    if (!SaveAsset(*this, Foreign) || !SaveAsset(*this, Mesh)
        || !CheckSelectedWithNativeMaterial(*this, Original)) return false;

    AddInfo(TEXT("REACHIN_UE69_ASSETS_GENERATE_PASS geometry-only, selected, ownership, collision, rollback, repeat, undo/redo, 14 bundle assets saved"));
    return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FReachinMaterialAssetReopen, "ReachinStockings.MaterialAssets.Reopen",
    EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FReachinMaterialAssetReopen::RunTest(const FString&)
{
    UStaticMesh* Mesh = LoadObject<UStaticMesh>(nullptr, MeshPath);
    if (!TestTrue(TEXT("Fresh native mesh load"), RenderValid(Mesh))) return false;
    FString Original, Changed, Failed;
    FCoreMesh CoreA, CoreB;
    if (!Recipes(*this, Original, Changed, Failed)
        || !Capture(*this, Original, CoreA) || !Capture(*this, Changed, CoreB)) return false;
    UMaterialInstanceConstant* A = Cast<UMaterialInstanceConstant>(Mesh->GetMaterial(0));
    TArray<UObject*> AssetsA;
    if (!CheckBundle(*this, A, CoreA.Material.GetValue(), AssetsA)) return false;

    FGenerateInput Input;
    Input.DestinationPackage = MeshPackage;
    Input.Recipe = Original;
    Input.bGenerateNativeMaterial = true;
    FNativeMaterialReceipt Receipt;
    UStaticMesh* Result = nullptr;
    if (!Generate(*this, Input, Result, Receipt)
        || !TestTrue(TEXT("Saved material/mesh ownership and receipt survive reopen"),
            Result == Mesh && Receipt.bReused && Mesh->GetMaterial(0) == A
            && !Receipt.Shading.IsEmpty() && !Receipt.Limitations.IsEmpty())) return false;
    Input.Recipe = Changed;
    if (!Generate(*this, Input, Result, Receipt)) return false;
    UMaterialInstanceConstant* B = Cast<UMaterialInstanceConstant>(Mesh->GetMaterial(0));
    TArray<UObject*> AssetsB;
    if (!TestTrue(TEXT("Saved alternate owned B bundle is reused after fresh process"),
            Result == Mesh && B && A != B && Receipt.bReused && RenderValid(Mesh))
        || !CheckBundle(*this, B, CoreB.Material.GetValue(), AssetsB)) return false;
    for (UObject* O : AssetsA)
        if (!TestFalse(TEXT("Reusing A never dirties its assets"), O->GetOutermost()->IsDirty())) return false;
    for (UObject* O : AssetsB)
        if (!TestFalse(TEXT("Reusing B never dirties its assets"), O->GetOutermost()->IsDirty())) return false;
    AddInfo(TEXT("REACHIN_UE69_ASSETS_REOPEN_PASS two persisted editable bundles, bytewise four texture maps each, graph bindings and dedup"));
    return true;
}

#endif
