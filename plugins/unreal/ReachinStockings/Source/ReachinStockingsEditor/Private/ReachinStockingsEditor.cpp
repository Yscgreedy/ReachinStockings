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

void Generate(EBodySelection Selection, bool bChooseRecipe)
{
    if (!GEditor || GEditor->PlayWorld)
    {
        FMessageDialog::Open(EAppMsgType::Ok, LOCTEXT("EditorOnly", "Stop Play in Editor first."));
        return;
    }

    Reachin::FGenerateInput Input;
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
    if (!Reachin::ReadRecipe(RecipePath, Input.Recipe, Error) || !Reachin::GenerateAsset(Input, Result, Error))
    {
        FMessageDialog::Open(EAppMsgType::Ok, FText::FromString(Error));
        return;
    }

    FNotificationInfo Info(FText::Format(
        LOCTEXT("Generated", "Generated {0}. Save the asset when ready."),
        FText::FromString(Input.DestinationPackage)));
    Info.ExpireDuration = 10.0f;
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
            FSlateIcon(), FUIAction(FExecuteAction::CreateStatic(&Generate, EBodySelection::Bundled, false)));
        Section.AddMenuEntry(TEXT("ReachinSelectedAsset"), LOCTEXT("SelectedAsset", "Generate for Selected Body Asset…"),
            LOCTEXT("SelectedAssetTip", "Use the selected Content Browser Static Mesh and choose a recipe."),
            FSlateIcon(), FUIAction(FExecuteAction::CreateStatic(&Generate, EBodySelection::ContentBrowser, true)));
        Section.AddMenuEntry(TEXT("ReachinSelectedActor"), LOCTEXT("SelectedActor", "Generate for Selected Body Actor…"),
            LOCTEXT("SelectedActorTip", "Fit the selected Static Mesh Actor, including its positive component scale."),
            FSlateIcon(), FUIAction(FExecuteAction::CreateStatic(&Generate, EBodySelection::LevelActor, true)));
    }
};

IMPLEMENT_MODULE(FReachinStockingsEditorModule, ReachinStockingsEditor)

#undef LOCTEXT_NAMESPACE
