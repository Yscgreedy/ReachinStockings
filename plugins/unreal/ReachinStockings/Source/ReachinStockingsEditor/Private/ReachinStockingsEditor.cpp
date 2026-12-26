#include "ReachinStaticMesh.h"

#include "AssetRegistry/AssetData.h"
#include "ContentBrowserModule.h"
#include "DesktopPlatformModule.h"
#include "Editor.h"
#include "Selection.h"
#include "Engine/StaticMesh.h"
#include "Engine/StaticMeshActor.h"
#include "Components/StaticMeshComponent.h"
#include "Framework/Application/SlateApplication.h"
#include "Framework/Commands/UIAction.h"
#include "Framework/Notifications/NotificationManager.h"
#include "IContentBrowserSingleton.h"
#include "IDesktopPlatform.h"
#include "Misc/Crc.h"
#include "Misc/MessageDialog.h"
#include "Modules/ModuleManager.h"
#include "ObjectTools.h"
#include "Textures/SlateIcon.h"
#include "ToolMenus.h"
#include "Widgets/Notifications/SNotificationList.h"

#define LOCTEXT_NAMESPACE "ReachinStockings"

namespace
{
enum class EBodySelection { Bundled, ContentBrowser, LevelActor };

bool ResolveBody(EBodySelection Selection, Reachin::FGenerateInput& Input, FString& Error)
{
    FString BodyName = TEXT("Bundled");
    if (Selection == EBodySelection::ContentBrowser)
    {
        auto& Browser = FModuleManager::LoadModuleChecked<FContentBrowserModule>(TEXT("ContentBrowser")).Get();
        TArray<FAssetData> Assets;
        Browser.GetSelectedAssets(Assets);
        Input.Body = Assets.Num() == 1 ? Cast<UStaticMesh>(Assets[0].GetAsset()) : nullptr;
        if (!Input.Body)
        {
            Error = TEXT("Select exactly one Static Mesh body asset in the Content Browser.");
            return false;
        }
        BodyName = Input.Body->GetName();
    }
    else if (Selection == EBodySelection::LevelActor)
    {
        USelection* Actors = GEditor->GetSelectedActors();
        AStaticMeshActor* Actor = Actors && Actors->Num() == 1 ? Cast<AStaticMeshActor>(Actors->GetSelectedObject(0)) : nullptr;
        UStaticMeshComponent* Component = Actor ? Actor->GetStaticMeshComponent() : nullptr;
        Input.Body = Component ? Component->GetStaticMesh() : nullptr;
        if (!Input.Body)
        {
            Error = TEXT("Select exactly one Static Mesh Actor with a source mesh.");
            return false;
        }
        Input.ComponentScale = Component->GetComponentTransform().GetScale3D();
        Input.PlacementKey = Actor->GetPathName();
        BodyName = Input.Body->GetName();
    }
    const FString Key = Input.Body
        ? Input.Body->GetPathName() + TEXT("|") + Input.PlacementKey
        : TEXT("Bundled");
    const FString Clean = ObjectTools::SanitizeObjectName(BodyName).Left(48);
    Input.DestinationPackage = FString::Printf(TEXT("/Game/ReachinStockings/Generated/SM_%s_Stockings_%08x"),
        *Clean, FCrc::StrCrc32(*Key));
    return true;
}

void Generate(EBodySelection Selection, bool bChooseRecipe, bool bNativeMaterial, bool bMicroNormal, bool bKnitDirection)
{
    if (!GEditor || GEditor->PlayWorld)
    {
        FMessageDialog::Open(EAppMsgType::Ok, LOCTEXT("EditorOnly", "Stop Play in Editor first."));
        return;
    }

    Reachin::FGenerateInput Input;
    Input.bGenerateNativeMaterial = bNativeMaterial;
    Input.bEnableMicroNormal = bMicroNormal;
    Input.bEnableKnitDirection = bKnitDirection;
    FString Error;
    if (!ResolveBody(Selection, Input, Error))
    {
        FMessageDialog::Open(EAppMsgType::Ok, FText::FromString(Error));
        return;
    }

    FString RecipePath = Reachin::PluginRelativePath(TEXT("Resources/black.rsk.json"));
    if (bChooseRecipe)
    {
        IDesktopPlatform* Desktop = FDesktopPlatformModule::Get();
        if (!Desktop)
        {
            FMessageDialog::Open(EAppMsgType::Ok, LOCTEXT("NoFileDialog", "The platform recipe file chooser is unavailable."));
            return;
        }
        const void* Parent = FSlateApplication::Get().FindBestParentWindowHandleForDialogs(nullptr);
        TArray<FString> Files;
        if (!Desktop->OpenFileDialog(Parent, TEXT("Select a ReachinStockings recipe"), FString(), FString(),
            TEXT("ReachinStockings recipes (*.rsk.json)|*.rsk.json"), EFileDialogFlags::None, Files)
            || Files.Num() != 1)
        {
            return;
        }
        RecipePath = MoveTemp(Files[0]);
    }

    UStaticMesh* Result = nullptr;
    Reachin::FNativeMaterialReceipt Receipt;
    if (!Reachin::ReadRecipe(RecipePath, Input.Recipe, Error) || !Reachin::GenerateAsset(Input, Result, Error, &Receipt))
    {
        FMessageDialog::Open(EAppMsgType::Ok, FText::FromString(Error));
        return;
    }

    FText Message = FText::Format(
        LOCTEXT("Generated", "Generated {0}. Save the asset when ready."),
        FText::FromString(Input.DestinationPackage));
    if (bNativeMaterial)
    {
        const FString Details = Receipt.Shading + TEXT("\n") + Receipt.Opacity + TEXT("\n")
            + Receipt.Normal + TEXT("\n") + FString::Join(Receipt.Limitations, TEXT("\n"));
        UE_LOG(LogTemp, Display, TEXT("ReachinStockings native material: %s"), *Details);
        Message = FText::Format(LOCTEXT("GeneratedNative",
            "Generated {0} with native material. Save the mesh and its material bundle (Save All if appropriate).\n{1}\n{2}\nDetails and limitations: Output Log."),
            FText::FromString(Input.DestinationPackage), FText::FromString(Receipt.Shading), FText::FromString(Receipt.Opacity));
    }
    FNotificationInfo Info(Message);
    Info.ExpireDuration = bNativeMaterial ? 16.0f : 10.0f;
    FSlateNotificationManager::Get().AddNotification(Info);
}
}

class FReachinStockingsEditorModule final : public IModuleInterface
{
public:
    void StartupModule() override
    {
        UToolMenus::RegisterStartupCallback(FSimpleMulticastDelegate::FDelegate::CreateRaw(
            this, &FReachinStockingsEditorModule::RegisterMenus));
    }

    void ShutdownModule() override
    {
        UToolMenus::UnRegisterStartupCallback(this);
        UToolMenus::UnregisterOwner(this);
    }

private:
    void RegisterMenus()
    {
        FToolMenuOwnerScoped Owner(this);
        UToolMenu* Menu = UToolMenus::Get()->ExtendMenu(TEXT("LevelEditor.MainMenu.Tools"));
        FToolMenuSection& Section = Menu->FindOrAddSection(TEXT("ReachinStockings"), LOCTEXT("Section", "ReachinStockings"));
        Section.AddMenuEntry(TEXT("ReachinBundled"), LOCTEXT("Bundled", "Generate Bundled Stockings"),
            LOCTEXT("BundledTip", "Generate a native mesh using the frozen 20D recipe and bundled reference body."),
            FSlateIcon(), FUIAction(FExecuteAction::CreateStatic(&Generate, EBodySelection::Bundled, false, false, false, false)));
        Section.AddMenuEntry(TEXT("ReachinSelectedAsset"), LOCTEXT("SelectedAsset", "Generate for Selected Body Asset…"),
            LOCTEXT("SelectedAssetTip", "Use the selected Content Browser Static Mesh and choose a recipe."),
            FSlateIcon(), FUIAction(FExecuteAction::CreateStatic(&Generate, EBodySelection::ContentBrowser, true, false, false, false)));
        Section.AddMenuEntry(TEXT("ReachinSelectedActor"), LOCTEXT("SelectedActor", "Generate for Selected Body Actor…"),
            LOCTEXT("SelectedActorTip", "Fit the selected Static Mesh Actor, including its positive component scale."),
            FSlateIcon(), FUIAction(FExecuteAction::CreateStatic(&Generate, EBodySelection::LevelActor, true, false, false, false)));
        Section.AddMenuEntry(TEXT("ReachinNativeBundled"), LOCTEXT("NativeBundled", "Generate Bundled Stockings + Native Material"),
            LOCTEXT("NativeBundledTip", "Opt in to portable material creation. Existing user material assignments are protected."),
            FSlateIcon(), FUIAction(FExecuteAction::CreateStatic(&Generate, EBodySelection::Bundled, false, true, false, false)));
        Section.AddMenuEntry(TEXT("ReachinNativeSelectedAsset"), LOCTEXT("NativeAsset", "Generate for Selected Body Asset + Native Material…"),
            LOCTEXT("NativeAssetTip", "Use a selected body asset and recipe; create or reuse the native material bundle."),
            FSlateIcon(), FUIAction(FExecuteAction::CreateStatic(&Generate, EBodySelection::ContentBrowser, true, true, false, false)));
        Section.AddMenuEntry(TEXT("ReachinNativeSelectedActor"), LOCTEXT("NativeActor", "Generate for Selected Body Actor + Native Material…"),
            LOCTEXT("NativeActorTip", "Fit the chosen actor and opt in to editable native material assets."),
            FSlateIcon(), FUIAction(FExecuteAction::CreateStatic(&Generate, EBodySelection::LevelActor, true, true, false, false)));
        Section.AddMenuEntry(TEXT("ReachinMicroBundled"), LOCTEXT("MicroBundled", "Generate Bundled Stockings + Layered Micro Normals"),
            LOCTEXT("MicroBundledTip", "Opt in to native layered micro normals on the bundled body."),
            FSlateIcon(), FUIAction(FExecuteAction::CreateStatic(&Generate, EBodySelection::Bundled, false, true, true, false)));
        Section.AddMenuEntry(TEXT("ReachinMicroSelectedAsset"), LOCTEXT("MicroAsset", "Generate for Selected Body Asset + Layered Micro Normals…"),
            LOCTEXT("MicroAssetTip", "Generate native material and opt in to layered micro normals using the selected recipe."),
            FSlateIcon(), FUIAction(FExecuteAction::CreateStatic(&Generate, EBodySelection::ContentBrowser, true, true, true, false)));
        Section.AddMenuEntry(TEXT("ReachinMicroSelectedActor"), LOCTEXT("MicroActor", "Generate for Selected Body Actor + Layered Micro Normals…"),
            LOCTEXT("MicroActorTip", "Generate for the selected actor and opt in to layered micro normals."),
            FSlateIcon(), FUIAction(FExecuteAction::CreateStatic(&Generate, EBodySelection::LevelActor, true, true, true, false)));
        Section.AddMenuEntry(TEXT("ReachinKnitBundled"), LOCTEXT("KnitBundled", "Generate Bundled Stockings + Knit Direction"),
            LOCTEXT("KnitBundledTip", "Opt in to layered micro normals and nominal knit direction on Substrate; other hosts retain layered normals."),
            FSlateIcon(), FUIAction(FExecuteAction::CreateStatic(&Generate, EBodySelection::Bundled, false, true, true, true)));
        Section.AddMenuEntry(TEXT("ReachinKnitSelectedAsset"), LOCTEXT("KnitAsset", "Generate for Selected Body Asset + Knit Direction…"),
            LOCTEXT("KnitAssetTip", "Follow the knit direction field when available in the native Substrate material."),
            FSlateIcon(), FUIAction(FExecuteAction::CreateStatic(&Generate, EBodySelection::ContentBrowser, true, true, true, true)));
        Section.AddMenuEntry(TEXT("ReachinKnitSelectedActor"), LOCTEXT("KnitActor", "Generate for Selected Body Actor + Knit Direction…"),
            LOCTEXT("KnitActorTip", "Follow the knit direction field on the selected actor's generated native material."),
            FSlateIcon(), FUIAction(FExecuteAction::CreateStatic(&Generate, EBodySelection::LevelActor, true, true, true, true)));
    }
};

IMPLEMENT_MODULE(FReachinStockingsEditorModule, ReachinStockingsEditor)

#undef LOCTEXT_NAMESPACE
