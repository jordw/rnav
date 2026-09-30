Rails.application.routes.draw do
  root "home#index"

  # SEO landing pages
  get "p/*path", to: "public/seo#index", as: :seo
  get "about" => "pages#about"
  match "search", to: "search#show", via: [:get, :post]
  get "photos/search"

  resources :photos, only: [:index, :show, :new, :create] do
    resources :comments, except: [:destroy]
    member do
      post :like
    end
    collection do
      get :popular
    end
  end

  resource :profile, only: %i[show edit update]

  namespace :admin do
    resources :users
    get "stats", to: "dashboard#stats"
  end

  scope module: "public" do
    get "faq", to: "pages#faq"
  end

  scope "/api", module: "api", as: "api" do
    get "status", to: "health#show"
  end

  mount Sidekiq::Web => "/sidekiq"
  get "old", to: redirect("/new")
end
