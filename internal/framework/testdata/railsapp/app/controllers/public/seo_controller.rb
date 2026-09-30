module Public
  class SeoController < ApplicationController
    def index
      @page = SeoPage.find_by!(path: params[:path])
      render partial: "shared/watch_photo", locals: { photo: @page.photo } if request.xhr?
    end
  end
end
