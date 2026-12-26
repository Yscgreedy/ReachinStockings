#pragma once

#include "CoreMinimal.h"
#include "Templates/Function.h"
#include "reachin_ffi.h"

class UMaterial;
class UMaterialFunction;
class UMaterialInstanceConstant;
class UTexture2D;

namespace Reachin
{
    enum class ENativeMap : uint8 { BaseColor, Normal, ORM, Optics, MicroNormal, KnitAxis };

    // Owns a copy of ABI image bytes. UE Source expects BGRA8, with top row
    // first. #68 owns the sole V flip when writing the mesh's UV0.
    struct FNativeImage
    {
        int32 Width = 0;
        int32 Height = 0;
        bool bSRGB = false;
        TArray<uint8> BGRA;
    };

    struct FNativeMaterialPayload
    {
        ReachinOpenPbrSurface Surface{};
        TOptional<FNativeImage> BaseColor;
        TOptional<FNativeImage> Normal;
        TOptional<FNativeImage> ORM;
        TOptional<FNativeImage> Optics;
        TOptional<FNativeImage> MicroNormal;
        TOptional<FNativeImage> KnitAxis;
        FVector2f MicroTileScale = FVector2f(6,6);
        TArray<FString> Warnings;
        bool bHasTangents = false;
    };

    // The closure must return the original ABI status and copy last-error
    // text before a subsequent ABI call. No pointer outlives this function.
    using FReadTexture = TFunctionRef<int32(uint32, ReachinImageView&, FString&)>;
    bool CaptureNativeMaterial(const ReachinAssetsInfo& Info,
        const ReachinOpenPbrSurface& Surface, bool bHasTangents,
        FReadTexture Read, FNativeMaterialPayload& Out, FString& Error,
        const FString& Recipe = FString(), bool bEnableMicroNormal = false,
        bool bEnableKnitDirection = false);

    // Same authored reference period and legacy fallback as Blender's bridge.
    // The return value says whether the textile reference period was usable.
    bool ResolveMicroTileScale(const FString& Recipe, const ReachinAssetsInfo& Info, FVector2f& Scale);

    // Scalar reference for tests of the portable graph; no claims that this
    // substitutes for shader readback. RGB is R=coverage/G=covered T/B=fixed.
    float NativeOpacityReference(TOptional<FVector3f> OpticsRGB,
        float BakedAlpha, float NdotV, float Beta);

    // Caller allocates new transient or explicitly unregistered final-package assets, owns their lifetime,
    // and publishes them together with the generated mesh only after
    // compilation + validation. No AssetRegistry, package saves, project
    // settings changes, or modification of pre-existing assets in bridge.
    struct FNativeMaterialStage
    {
        UMaterialFunction* OpticsFunction = nullptr;
        UMaterial* Master = nullptr;
        UMaterialInstanceConstant* Instance = nullptr;
        UTexture2D* BaseColor = nullptr;
        UTexture2D* Normal = nullptr;
        UTexture2D* ORM = nullptr;
        UTexture2D* Optics = nullptr;
        bool bAllowUnregisteredPackages = false;
        UTexture2D* MicroNormal = nullptr;
        UMaterialFunction* LayeredNormalsFunction = nullptr;
        UTexture2D* KnitAxis = nullptr;
    };
    struct FNativeMaterialReceipt
    {
        FString Shading;
        FString Opacity;
        FString Normal;
        TArray<FString> Limitations;
        bool bReused = false;
    };
    // Finish only the staged, caller-owned textures; never wait for unrelated
    // assets. A compiled shader must not sample a placeholder resource.
    bool FinishNativeTextures(TArrayView<UTexture2D* const> Textures, FString& Error,
        bool bAllowUnregisteredPackages = false);
#if WITH_DEV_AUTOMATION_TESTS
    // Same texture initialization, coordinate graph and sampler as the real stocking.
    bool BuildMicroSamplingProbeForTest(UMaterial* Material,UTexture2D* Texture,
        const FNativeImage& Data,FVector2f Tile,FString& Error);
    // Real mesh material coupon; replace only the final BSDF with linear emission.
    bool BuildKnitWorldProbeForTest(UMaterial* Material,UTexture2D* Texture,
        const FNativeImage& Data,FVector2f Tile,FString& Error);
#endif
    bool BuildNativeMaterialStage(const FNativeMaterialPayload& Payload,
        const FNativeMaterialStage& Stage, FNativeMaterialReceipt& Receipt,
        FString& Error);
}
