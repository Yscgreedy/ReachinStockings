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
    enum class ENativeMap : uint8 { BaseColor, Normal, ORM, Optics };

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
        TArray<FString> Warnings;
        bool bHasTangents = false;
    };

    // The closure must return the original ABI status and copy last-error
    // text before a subsequent ABI call. No pointer outlives this function.
    using FReadTexture = TFunctionRef<int32(uint32, ReachinImageView&, FString&)>;
    bool CaptureNativeMaterial(const ReachinAssetsInfo& Info,
        const ReachinOpenPbrSurface& Surface, bool bHasTangents,
        FReadTexture ReadTexture, FNativeMaterialPayload& Out, FString& Error);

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
    bool BuildNativeMaterialStage(const FNativeMaterialPayload& Payload,
        const FNativeMaterialStage& Stage, FNativeMaterialReceipt& Receipt,
        FString& Error);
}
