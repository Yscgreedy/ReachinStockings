#pragma once

#include "CoreMinimal.h"
#include "ReachinNativeMaterial.h"
#include "UObject/StrongObjectPtr.h"

class UMaterialInterface;

namespace Reachin
{
// New assets are built in their final, unregistered packages. No transient-to-persistent
// rename, no files written and no modification of a pre-existing material bundle.
class FNativeMaterialAssets
{
public:
    ~FNativeMaterialAssets();
    FNativeMaterialAssets() = default;
    FNativeMaterialAssets(const FNativeMaterialAssets&) = delete;
    FNativeMaterialAssets& operator=(const FNativeMaterialAssets&) = delete;

    static bool AllowsReplacement(const FString& MeshPackage, UMaterialInterface* Current,
        FString& Error);
    bool Prepare(const FString& MeshPackage, const FNativeMaterialPayload& Payload,
        UMaterialInterface* Current, FString& Error);
    UMaterialInstanceConstant* GetInstance() const { return Stage.Instance; }
    const FNativeMaterialReceipt& GetReceipt() const { return Receipt; }
    void Publish();
#if WITH_DEV_AUTOMATION_TESTS
    static FString BundleRootForTest(const FString& MeshPackage, const FNativeMaterialPayload& Payload);
#endif

private:
    FNativeMaterialStage Stage;
    FNativeMaterialReceipt Receipt;
    TArray<TStrongObjectPtr<UObject>> NewAssets;
    TArray<TStrongObjectPtr<UObject>> ReusedAssets;
    FString Owner;
    FString Digest;
    bool bPublished = false;
};
}
